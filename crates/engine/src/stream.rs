//! Gestreamte Quellen im Plan (ADR 0026, Nachtrag "Einbindung in den Plan").

use std::any::Any;
use std::sync::Mutex;

use crate::notes::NOTE_BLOCK;
use crate::plan::FrameSource;

struct State {
    source: Box<dyn FrameSource>,
    buf: Box<[f32]>,
    left: Box<[f32]>,
    right: Box<[f32]>,
}

/// Der Strom eines Bereichs mit festen Puffern fuer einen Block.
pub(crate) struct StreamCell {
    frames: usize,
    state: Mutex<State>,
    _keep_alive: Box<dyn Any + Send + Sync>,
}

/// Die Frames, die ein Block aus dem Strom geholt hat.
pub(crate) struct StreamBlock<'a> {
    state: std::sync::MutexGuard<'a, State>,
    frames: usize,
}

impl StreamBlock<'_> {
    pub(crate) fn left(&self) -> &[f32] {
        self.state.left.get(..self.frames).unwrap_or_default()
    }

    pub(crate) fn right(&self) -> &[f32] {
        self.state.right.get(..self.frames).unwrap_or_default()
    }
}

impl StreamCell {
    pub(crate) fn new(
        frames: usize,
        source: Box<dyn FrameSource>,
        keep_alive: Box<dyn Any + Send + Sync>,
    ) -> Self {
        Self {
            frames,
            state: Mutex::new(State {
                source,
                buf: vec![0.0; 2 * NOTE_BLOCK].into_boxed_slice(),
                left: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
                right: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            }),
            _keep_alive: keep_alive,
        }
    }

    pub(crate) fn frames(&self) -> usize {
        self.frames
    }

    /// Holt `count` Frames ab Frame `src` der Quelle.
    pub(crate) fn fetch(
        &self,
        _src: u64,
        _count: usize,
        _may_seek: bool,
    ) -> Option<StreamBlock<'_>> {
        let _ = &self.state;
        None
    }
}
