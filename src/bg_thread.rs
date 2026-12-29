//! Non-generic thread-spawn helpers that erase the closure type before calling
//! `std::thread::spawn` / `std::thread::Builder::spawn`.
//!
//! Each distinct closure passed directly to `std::thread::spawn` otherwise
//! monomorphizes `spawn_unchecked_`, `__rust_begin_short_backtrace`,
//! `catch_unwind`, and `JoinInner` (~3–5 KiB each across ~200 call sites).

use std::io;
use std::thread::{self, JoinHandle};

pub(crate) fn spawn(f: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    spawn_boxed(Box::new(f))
}

#[inline(never)]
fn spawn_boxed(f: Box<dyn FnOnce() + Send + 'static>) -> JoinHandle<()> {
    thread::spawn(f)
}

pub(crate) fn spawn_named(
    name: String,
    f: impl FnOnce() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    spawn_named_boxed(name, Box::new(f))
}

#[inline(never)]
fn spawn_named_boxed(
    name: String,
    f: Box<dyn FnOnce() + Send + 'static>,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name(name).spawn(f)
}
