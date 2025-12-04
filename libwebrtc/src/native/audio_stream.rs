// Copyright 2023 LiveKit, Inc.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use cxx::SharedPtr;
use livekit_runtime::Stream;
use tokio::sync::mpsc;
use webrtc_sys::audio_track as sys_at;

use crate::{audio_frame::AudioFrame, audio_track::RtcAudioTrack};

pub struct NativeAudioStream {
    native_sink: SharedPtr<sys_at::ffi::NativeAudioSink>,
    audio_track: RtcAudioTrack,
    frame_rx: mpsc::UnboundedReceiver<AudioFrame<'static>>,
}

impl NativeAudioStream {
    pub fn new(audio_track: RtcAudioTrack, sample_rate: i32, num_channels: i32) -> Self {
        let (frame_tx, frame_rx) = mpsc::unbounded_channel();
        let observer = Arc::new(AudioTrackObserver { frame_tx });
        let native_sink = sys_at::ffi::new_native_audio_sink(
            Box::new(sys_at::AudioSinkWrapper::new(observer.clone())),
            sample_rate,
            num_channels,
        );

        let audio = unsafe { sys_at::ffi::media_to_audio(audio_track.sys_handle()) };
        audio.add_sink(&native_sink);

        Self { native_sink, audio_track, frame_rx }
    }

    pub fn track(&self) -> RtcAudioTrack {
        self.audio_track.clone()
    }

    pub fn close(&mut self) {
        let audio = unsafe { sys_at::ffi::media_to_audio(self.audio_track.sys_handle()) };
        audio.remove_sink(&self.native_sink);

        self.frame_rx.close();
    }

    /// Drain all buffered audio frames from the internal channel.
    /// Returns the number of frames that were dropped.
    /// This is useful when the consumer is slow and frames are accumulating.
    pub fn drain_buffer(&mut self) -> u64 {
        let mut dropped = 0u64;
        // Use try_recv to drain without blocking
        while self.frame_rx.try_recv().is_ok() {
            dropped += 1;
        }
        dropped
    }
}

impl Drop for NativeAudioStream {
    fn drop(&mut self) {
        self.close();
    }
}

impl Stream for NativeAudioStream {
    type Item = AudioFrame<'static>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context) -> Poll<Option<Self::Item>> {
        self.frame_rx.poll_recv(cx)
    }
}

pub struct AudioTrackObserver {
    frame_tx: mpsc::UnboundedSender<AudioFrame<'static>>,
}

impl sys_at::AudioSink for AudioTrackObserver {
    fn on_data(&self, data: &[i16], sample_rate: i32, nb_channels: usize, nb_frames: usize) {
        let _ = self.frame_tx.send(AudioFrame {
            data: data.to_owned().into(),
            sample_rate: sample_rate as u32,
            num_channels: nb_channels as u32,
            samples_per_channel: nb_frames as u32,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper function that simulates the drain_buffer logic on an unbounded channel.
    /// This tests the core drain pattern without requiring WebRTC infrastructure.
    fn drain_channel(rx: &mut mpsc::UnboundedReceiver<AudioFrame<'static>>) -> u64 {
        let mut dropped = 0u64;
        while rx.try_recv().is_ok() {
            dropped += 1;
        }
        dropped
    }

    fn create_test_frame(id: u32) -> AudioFrame<'static> {
        AudioFrame {
            data: vec![id as i16; 480].into(),
            sample_rate: 48000,
            num_channels: 1,
            samples_per_channel: 480,
        }
    }

    #[test]
    fn test_drain_buffer_empty_channel() {
        let (_tx, mut rx) = mpsc::unbounded_channel::<AudioFrame<'static>>();
        let dropped = drain_channel(&mut rx);
        assert_eq!(dropped, 0, "Empty channel should return 0 dropped frames");
    }

    #[test]
    fn test_drain_buffer_with_frames() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AudioFrame<'static>>();

        // Send 100 frames to simulate accumulated buffer
        for i in 0..100 {
            tx.send(create_test_frame(i)).unwrap();
        }

        let dropped = drain_channel(&mut rx);
        assert_eq!(dropped, 100, "Should have drained 100 frames");

        // Channel should now be empty
        let dropped_after = drain_channel(&mut rx);
        assert_eq!(dropped_after, 0, "Channel should be empty after drain");
    }

    #[test]
    fn test_drain_buffer_partial_consumption() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AudioFrame<'static>>();

        // Send 50 frames
        for i in 0..50 {
            tx.send(create_test_frame(i)).unwrap();
        }

        // Consume 10 frames normally
        for _ in 0..10 {
            rx.try_recv().unwrap();
        }

        // Drain remaining 40
        let dropped = drain_channel(&mut rx);
        assert_eq!(dropped, 40, "Should have drained remaining 40 frames");
    }

    #[test]
    fn test_drain_buffer_closed_sender() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AudioFrame<'static>>();

        // Send some frames
        for i in 0..10 {
            tx.send(create_test_frame(i)).unwrap();
        }

        // Drop sender to close channel
        drop(tx);

        // Drain should still work
        let dropped = drain_channel(&mut rx);
        assert_eq!(dropped, 10, "Should drain frames even after sender is dropped");

        // Subsequent drain should return 0
        let dropped_after = drain_channel(&mut rx);
        assert_eq!(dropped_after, 0, "Should return 0 after channel is fully drained");
    }

    #[test]
    fn test_drain_buffer_large_accumulation() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AudioFrame<'static>>();

        // Simulate a slow consumer scenario with 10000 accumulated frames
        // (at 48kHz with 10ms frames = 100 frames/sec, this is ~100 seconds of audio)
        const ACCUMULATED_FRAMES: u32 = 10000;
        for i in 0..ACCUMULATED_FRAMES {
            tx.send(create_test_frame(i)).unwrap();
        }

        let dropped = drain_channel(&mut rx);
        assert_eq!(
            dropped, ACCUMULATED_FRAMES as u64,
            "Should handle large accumulation of {} frames",
            ACCUMULATED_FRAMES
        );
    }
}
