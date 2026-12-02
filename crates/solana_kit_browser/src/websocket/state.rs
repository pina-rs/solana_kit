//! Event ownership without detached work or callback cycles.
use super::{WsConfig, WsError};
use solana_kit_client::subscriptions::ReceivedFrame;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, task::Waker};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{CloseEvent, Event, MessageEvent, WebSocket};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Connecting,
    Open,
    Closing,
    Closed,
}
pub(super) struct State {
    pub phase: Phase,
    pub queue: VecDeque<ReceivedFrame>,
    pub bytes: usize,
    pub failure: Option<WsError>,
    pub waker: Option<Waker>,
}
pub(super) struct Shared {
    pub socket: WebSocket,
    pub state: RefCell<State>,
    pub config: WsConfig,
}
impl Shared {
    pub fn stop(&self, failure: Option<WsError>) {
        let waker = {
            let mut state = self.state.borrow_mut();

            if state.phase == Phase::Closed {
                return;
            }

            state.phase = Phase::Closed;
            state.failure = failure;
            state.queue.clear();
            state.bytes = 0;
            state.waker.take()
        };
        self.detach();
        // The browser exposes close as fallible even during terminal cleanup.
        // Its result cannot replace the first terminal cause.
        let _ = self.socket.close();
        wake(waker);
    }
    pub fn detach(&self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
    }
    fn open(&self) {
        let waker = {
            let mut state = self.state.borrow_mut();

            if state.phase != Phase::Connecting {
                return;
            }

            state.phase = Phase::Open;
            state.waker.take()
        };
        wake(waker);
    }
    /// Reserves both queue budgets before copying data out of browser-owned storage.
    fn message(&self, event: MessageEvent) {
        if self.state.borrow().phase != Phase::Open {
            return;
        }

        match self.enqueue_message(event) {
            Ok(waker) => wake(waker),
            Err(error) => self.stop(Some(error)),
        }
    }

    fn enqueue_message(&self, event: MessageEvent) -> Result<Option<Waker>, WsError> {
        let incoming = Incoming::new(event.data(), self.config.message_bytes)?;
        let mut state = self.state.borrow_mut();

        if !self.has_queue_capacity(&state, incoming.len()) {
            return Err(WsError::QueueLimit);
        }

        let frame = incoming.copy()?;
        state.bytes += frame.len();
        state.queue.push_back(frame);
        Ok(state.waker.take())
    }

    fn has_queue_capacity(&self, state: &State, len: usize) -> bool {
        state.queue.len() < self.config.queue_messages
            && len <= self.config.queue_bytes.saturating_sub(state.bytes)
    }
}
enum Incoming {
    ReadyText(String),
    Text(js_sys::JsString, usize),
    Binary(js_sys::Uint8Array, usize),
}
impl Incoming {
    /// Validates incoming text or binary payloads against `max` before copying.
    fn new(data: wasm_bindgen::JsValue, max: usize) -> Result<Self, WsError> {
        let incoming = if let Some(text) = data.dyn_ref::<js_sys::JsString>() {
            Self::from_text(text, max)?
        } else if data.is_instance_of::<js_sys::ArrayBuffer>() {
            Self::from_binary(&data)?
        } else {
            return Err(WsError::Binary);
        };

        if incoming.len() > max {
            return Err(WsError::MessageLimit);
        }

        Ok(incoming)
    }

    /// Uses a single FFI copy when worst-case UTF-16 expansion fits in `max`, otherwise chunks.
    fn from_text(text: &js_sys::JsString, max: usize) -> Result<Self, WsError> {
        let units = usize::try_from(text.length()).map_err(|_| WsError::MessageLimit)?;

        // Every UTF-16 code unit encodes to at least 1 UTF-8 byte.
        if units > max {
            return Err(WsError::MessageLimit);
        }

        // Every UTF-16 code unit encodes to at most 3 UTF-8 bytes; when the worst-case
        // bound already fits in `max`, copy once in a single FFI call instead of scanning.
        if units.saturating_mul(3) <= max {
            let owned = text.as_string().ok_or(WsError::Binary)?;

            return Ok(Self::ReadyText(owned));
        }

        let bytes = utf8_len_chunked(text, units, max)?;
        Ok(Self::Text(text.clone(), bytes))
    }

    fn from_binary(data: &wasm_bindgen::JsValue) -> Result<Self, WsError> {
        let bytes = js_sys::Uint8Array::new(data);
        let len = usize::try_from(bytes.length()).map_err(|_| WsError::MessageLimit)?;
        Ok(Self::Binary(bytes, len))
    }

    fn len(&self) -> usize {
        match self {
            Self::ReadyText(text) => text.len(),
            Self::Text(_, len) | Self::Binary(_, len) => *len,
        }
    }

    fn copy(self) -> Result<ReceivedFrame, WsError> {
        match self {
            Self::ReadyText(text) => Ok(ReceivedFrame::Text(text)),
            Self::Text(text, _) => text
                .as_string()
                .map(ReceivedFrame::Text)
                .ok_or(WsError::Binary),
            Self::Binary(bytes, _) => Ok(ReceivedFrame::Binary(bytes.to_vec())),
        }
    }
}

/// Measures exact UTF-8 byte length in 4 KiB UTF-16 chunks without splitting surrogate pairs,
/// cutting FFI crossings from 2 per code unit to 1 per 4096 code units while bounding memory.
fn utf8_len_chunked(text: &js_sys::JsString, units: usize, max: usize) -> Result<usize, WsError> {
    const CHUNK_UNITS: u32 = 4096;
    const HIGH_SURROGATE_MIN: f64 = 55296.0;
    const HIGH_SURROGATE_MAX: f64 = 56319.0;

    let total = u32::try_from(units).map_err(|_| WsError::MessageLimit)?;
    let mut offset = 0u32;
    let mut bytes = 0usize;

    while offset < total {
        let mut end = offset.saturating_add(CHUNK_UNITS).min(total);

        if end < total {
            let last = text.char_code_at(end - 1);

            if (HIGH_SURROGATE_MIN..=HIGH_SURROGATE_MAX).contains(&last) {
                end += 1;
            }
        }

        let chunk = text.slice(offset, end);
        let chunk_str = chunk.as_string().ok_or(WsError::Binary)?;
        bytes = bytes
            .checked_add(chunk_str.len())
            .ok_or(WsError::MessageLimit)?;

        if bytes > max {
            return Err(WsError::MessageLimit);
        }

        offset = end;
    }

    Ok(bytes)
}
fn wake(waker: Option<Waker>) {
    if let Some(waker) = waker {
        waker.wake();
    }
}
/// Closures stay allocated until owner Drop, including while a terminal callback returns.
pub(super) struct Handlers {
    _open: Closure<dyn FnMut(Event)>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _error: Closure<dyn FnMut(Event)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
}
impl Handlers {
    // Weak references break the socket-to-closure cycle. The owner retains closures
    // after terminal detachment so an executing callback can return safely.
    pub fn install(shared: &Rc<Shared>) -> Self {
        let weak = Rc::downgrade(shared);
        let open = Closure::new(move |_: Event| {
            if let Some(shared) = weak.upgrade() {
                shared.open();
            }
        });

        let weak = Rc::downgrade(shared);
        let message = Closure::new(move |event: MessageEvent| {
            if let Some(shared) = weak.upgrade() {
                shared.message(event);
            }
        });

        let weak = Rc::downgrade(shared);
        let error = Closure::new(move |_: Event| {
            if let Some(shared) = weak.upgrade() {
                shared.stop(Some(WsError::Browser));
            }
        });

        let weak = Rc::downgrade(shared);
        let close = Closure::new(move |event: CloseEvent| {
            if let Some(shared) = weak.upgrade() {
                let closing = shared.state.borrow().phase == Phase::Closing;
                let failure = (!closing).then_some(WsError::PeerClosed {
                    code: event.code(),
                    clean: event.was_clean(),
                });
                shared.stop(failure);
            }
        });

        let socket = &shared.socket;
        socket.set_onopen(Some(open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
        socket.set_onerror(Some(error.as_ref().unchecked_ref()));
        socket.set_onclose(Some(close.as_ref().unchecked_ref()));

        Self {
            _open: open,
            _message: message,
            _error: error,
            _close: close,
        }
    }
}
