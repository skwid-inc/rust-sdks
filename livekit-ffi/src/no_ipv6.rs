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

//! Refuse AF_INET6 socket creation before it reaches the kernel.
//!
//! On hosts where IPv6 is disabled via kernel boot parameter, every
//! socket(AF_INET6) syscall makes the kernel exec `modprobe net-pf-10`.
//! libwebrtc's BasicNetworkManager probes the default IPv6 route with a UDP6
//! socket to 2001:4860:4860::8888 on every network refresh (~2s while a
//! session is active), producing a modprobe storm. The linker flag
//! `--wrap=socket` (see build.rs) redirects every socket() reference linked
//! into this cdylib — including static libwebrtc — to __wrap_socket below.
//!
//! Set LIVEKIT_ALLOW_IPV6=1 to restore pass-through behavior.

use std::os::raw::c_int;
use std::sync::atomic::{AtomicI32, Ordering};

const AF_INET6: c_int = 10;
const EAFNOSUPPORT: c_int = 97;

extern "C" {
    fn __real_socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
    fn __errno_location() -> *mut c_int;
}

static ALLOW_IPV6: AtomicI32 = AtomicI32::new(-1);

fn ipv6_allowed() -> bool {
    match ALLOW_IPV6.load(Ordering::Relaxed) {
        -1 => {
            let allowed = std::env::var_os("LIVEKIT_ALLOW_IPV6")
                .map(|v| v == "1")
                .unwrap_or(false);
            ALLOW_IPV6.store(allowed as i32, Ordering::Relaxed);
            allowed
        }
        v => v == 1,
    }
}

#[no_mangle]
pub unsafe extern "C" fn __wrap_socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int {
    if domain == AF_INET6 && !ipv6_allowed() {
        *__errno_location() = EAFNOSUPPORT;
        return -1;
    }
    __real_socket(domain, ty, protocol)
}
