//! Write a Copilot plugin that runs on the user's device ([README](../README.md)).

mod host;
mod server;

pub use host::{
    HttpRequest, HttpResponse, address, fetch, now, random, read, read_secret, write, write_secret,
};
pub use serde_json;
pub use server::Plugin;

#[doc(hidden)]
pub mod exports {
    pub use crate::host::{allocate, answer, take};
    pub use crate::server::receive;
}

/// Exports a [`Plugin`] from a `cdylib` crate, once per crate.
#[macro_export]
macro_rules! plugin {
    ($plugin:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn copilot_allocate(length: usize) -> *mut u8 {
            $crate::exports::allocate(length)
        }

        /// # Safety
        ///
        /// `pointer` comes from `copilot_allocate(length)`, is filled, and is passed once.
        #[unsafe(no_mangle)]
        unsafe extern "C" fn copilot_receive(pointer: *mut u8, length: usize) {
            // SAFETY: the host keeps the contract above.
            let line = unsafe { $crate::exports::take(pointer, length) };
            $crate::exports::receive::<$plugin>(&line);
        }

        /// # Safety
        ///
        /// `pointer` comes from `copilot_allocate(length)`, is filled, and is passed once.
        #[unsafe(no_mangle)]
        unsafe extern "C" fn copilot_answer(request: u32, pointer: *mut u8, length: usize) {
            // SAFETY: the host keeps the contract above.
            let answer = unsafe { $crate::exports::take(pointer, length) };
            $crate::exports::answer(request, &answer);
        }
    };
}
