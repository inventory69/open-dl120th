//! A DL-120TH in memory, for tests. It answers the protocol the way a real
//! unit does and can fail the ways real units fail.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use crate::logger::{BLOCK, CONFIG_BLOCK, Config};

const CONFIG_AT: usize = CONFIG_BLOCK as usize * BLOCK;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    /// Stops answering after this many bytes in total, as if unplugged half-way
    /// or cut off by the host: reads then time out.
    SilentAfter(usize),
    /// Every read returns `0xff`, the state the vendor request leaves a unit in.
    AllFf,
    /// The IN endpoint stalls.
    Stall,
    /// The logger is gone.
    Disconnected,
    /// A written configuration is answered with this code instead of `0xff`.
    RejectWrite(u8),
}

pub struct FakeLogger {
    /// Sample memory from address 0, the configuration record at block 0x10.
    pub memory: Vec<u8>,
    /// Every message the host sent, in order: 3-byte commands and 64-byte records.
    pub received: Vec<Vec<u8>>,
    pub fault: Option<Fault>,
    /// Answer bytes the host has not read yet.
    pending: VecDeque<u8>,
    /// Bytes received that do not make a whole message yet.
    partial: Vec<u8>,
    awaiting_config: bool,
    stuck: bool,
    answered: usize,
}

impl FakeLogger {
    /// A unit holding `config` and the readings `samples` (temperature and
    /// humidity in tenths).
    pub fn new(config: &Config, samples: &[(i16, i16)]) -> Self {
        let mut memory = vec![0; CONFIG_AT + BLOCK];
        memory[CONFIG_AT..CONFIG_AT + 64].copy_from_slice(config.as_bytes());
        for (i, (t, h)) in samples.iter().enumerate() {
            memory[i * 4..i * 4 + 2].copy_from_slice(&t.to_le_bytes());
            memory[i * 4 + 2..i * 4 + 4].copy_from_slice(&h.to_le_bytes());
        }
        Self {
            memory,
            received: Vec::new(),
            fault: None,
            pending: VecDeque::new(),
            partial: Vec::new(),
            awaiting_config: false,
            stuck: false,
            answered: 0,
        }
    }

    pub fn config(&self) -> Config {
        Config::from_bytes(self.memory[CONFIG_AT..CONFIG_AT + 64].try_into().unwrap())
    }

    /// A USB reset: drops a transfer that was cut off, so the unit answers again.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.partial.clear();
        self.awaiting_config = false;
        self.stuck = false;
    }

    fn handle(&mut self, msg: &[u8]) {
        // a real unit hangs when a new command comes before its last answer was read
        self.stuck |= !self.pending.is_empty();
        if self.stuck {
            return;
        }
        if self.awaiting_config {
            self.awaiting_config = false;
            self.memory[CONFIG_AT..CONFIG_AT + 64].copy_from_slice(msg);
            let ack = match self.fault {
                Some(Fault::RejectWrite(code)) => code,
                _ => 0xff,
            };
            self.pending.push_back(ack);
            return;
        }
        match *msg {
            [0x00, block, packets] => {
                let at = block as usize * BLOCK;
                if let Some(data) = self.memory.get(at..at + packets as usize * 64) {
                    self.pending.extend([0x02, 0x00, 0x00]);
                    self.pending.extend(data);
                }
            }
            [0x01, 0x40, 0x00] => self.awaiting_config = true,
            _ => {}
        }
    }
}

impl Write for FakeLogger {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.fault == Some(Fault::Disconnected) {
            return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "device disconnected"));
        }
        self.partial.extend_from_slice(buf);
        loop {
            let len = if self.awaiting_config { 64 } else { 3 };
            if self.partial.len() < len {
                return Ok(buf.len());
            }
            let msg: Vec<u8> = self.partial.drain(..len).collect();
            self.handle(&msg);
            self.received.push(msg);
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for FakeLogger {
    /// Answers come in USB packets of at most 64 bytes.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let limit = match self.fault {
            Some(Fault::Disconnected) => {
                return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "device disconnected"));
            }
            Some(Fault::Stall) => return Err(io::Error::new(io::ErrorKind::ConnectionReset, "endpoint stalled")),
            Some(Fault::AllFf) => {
                let n = buf.len().min(64);
                buf[..n].fill(0xff);
                return Ok(n);
            }
            Some(Fault::SilentAfter(total)) => total.saturating_sub(self.answered),
            // a hung unit sends nothing, not even the rest of the cut-off answer
            _ if self.stuck => 0,
            _ => usize::MAX,
        };
        let n = buf.len().min(64).min(self.pending.len()).min(limit);
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"));
        }
        for (b, p) in buf.iter_mut().zip(self.pending.drain(..n)) {
            *b = p;
        }
        self.answered += n;
        Ok(n)
    }
}

/// One fake unit shared between a test and the thread that talks to it, the
/// way the GUI talks to a logger.
#[derive(Clone)]
pub struct SharedFake(pub Arc<Mutex<FakeLogger>>);

impl SharedFake {
    pub fn new(fake: FakeLogger) -> Self {
        Self(Arc::new(Mutex::new(fake)))
    }
    pub fn get(&self) -> std::sync::MutexGuard<'_, FakeLogger> {
        self.0.lock().unwrap()
    }
}

impl Read for SharedFake {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.get().read(buf)
    }
}

impl Write for SharedFake {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.get().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
