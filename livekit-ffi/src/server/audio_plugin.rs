use std::{
    pin::Pin,
    task::{Context, Poll},
};

use futures_util::Stream;
use livekit::{
    webrtc::{audio_stream::native::NativeAudioStream, prelude::AudioFrame},
    AudioFilterAudioStream,
};

pub trait AudioStream: Stream<Item = AudioFrame<'static>> + Send + Sync + Unpin {
    fn close(&mut self);
}

pub enum AudioStreamKind {
    Native(NativeAudioStream),
    Filtered(AudioFilterAudioStream),
}

impl Stream for AudioStreamKind {
    type Item = AudioFrame<'static>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context) -> Poll<Option<Self::Item>> {
        match self.get_mut() {
            AudioStreamKind::Native(native_stream) => Pin::new(native_stream).poll_next(cx),
            AudioStreamKind::Filtered(duration_stream) => Pin::new(duration_stream).poll_next(cx),
        }
    }
}

impl AudioStreamKind {
    /// Drain all buffered audio frames from the stream.
    /// Returns the number of frames that were dropped.
    pub fn drain_buffer(&mut self) -> u64 {
        match self {
            AudioStreamKind::Native(native_stream) => native_stream.drain_buffer(),
            AudioStreamKind::Filtered(filtered_stream) => filtered_stream.drain_buffer(),
        }
    }
}
