//! Single decoder cursor shared by the original and stitched views.
use crate::queue::MediaInput;
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};
/// Exactly one decoder consumes this cursor at a time. Reopening a decoder
/// does not reopen the network connection or spawn another resolver.
#[derive(Clone)]
pub(super) struct SharedInput(Arc<Mutex<Box<dyn MediaInput>>>);

impl SharedInput {
    pub(super) fn new(input: Box<dyn MediaInput>) -> Self {
        Self(Arc::new(Mutex::new(input)))
    }
}

impl Read for SharedInput {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.lock().unwrap().read(out)
    }
}

impl Seek for SharedInput {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.lock().unwrap().seek(from)
    }
}
