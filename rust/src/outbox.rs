// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! What goes from the audio thread to the writer thread, with no wait and, once warm, with no allocation
//! (XTM (Ward-Beck XTM console) issue 301).

use super::broadcast_wave::Command;
use super::lock;
use std::collections::VecDeque;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::Mutex;

/// The commands that wait for the writer thread before the audio thread keeps them itself: more than two seconds of passes.
pub(super) const ROOM: usize = 1024;

/// The most empty blocks that are kept.
const MOST_EMPTY_BLOCKS: usize = 64;

/// The blocks that the writer thread is done with, for the audio thread to fill again.
static EMPTY_BLOCKS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

/// Gives the bytes of a block back, once they are written.
pub(super) fn give_back(mut bytes: Vec<u8>) {
    bytes.clear();
    let mut blocks = lock(&EMPTY_BLOCKS);
    if blocks.len() < MOST_EMPTY_BLOCKS {
        blocks.push(bytes);
    }
}

/// Gives an empty block: one that was used before, when there is one. It does not wait.
pub(super) fn empty_block() -> Vec<u8> {
    EMPTY_BLOCKS.try_lock().ok().and_then(|mut blocks| blocks.pop()).unwrap_or_default()
}

/// The way to the writer thread.
///
/// Why: a queue with a fixed room allocates nothing. When a slow disk fills it, the audio thread keeps the commands in
/// order until there is room again, so that no sample is lost.
pub(super) struct Outbox {
    sender: SyncSender<Command>,
    kept: VecDeque<Command>,
}

impl Outbox {
    pub fn new(sender: SyncSender<Command>) -> Outbox {
        Outbox { sender, kept: VecDeque::new() }
    }

    /// Sends `command` after those that are kept.
    pub fn send(&mut self, command: Command) {
        self.send_kept();
        if self.kept.is_empty() {
            self.kept.extend(self.try_send(command));
        } else {
            self.kept.push_back(command);
        }
    }

    /// Sends what is kept, as far as there is room. Why: the audio thread calls it in each pass.
    pub fn send_kept(&mut self) {
        while let Some(command) = self.kept.pop_front() {
            if let Some(command) = self.try_send(command) {
                return self.kept.push_front(command);
            }
        }
    }

    /// Gives the command back when there is no room for it. With no writer thread it goes nowhere.
    fn try_send(&self, command: Command) -> Option<Command> {
        match self.sender.try_send(command) {
            Err(TrySendError::Full(command)) => Some(command),
            Ok(()) | Err(TrySendError::Disconnected(_)) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk that is slow for longer than the queue has room: each command arrives, in order.
    #[test]
    fn a_full_queue_loses_nothing_and_keeps_the_order() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(3);
        let mut outbox = Outbox::new(sender);
        for id in 0..10 {
            outbox.send(Command::Close { id });
        }
        let mut arrived = Vec::new();
        for _pass in 0..4 {
            arrived.extend(receiver.try_iter().map(|command| match command {
                Command::Close { id } => id,
                _ => panic!("only ends were sent"),
            }));
            outbox.send_kept();
        }
        assert_eq!(arrived, (0..10).collect::<Vec<u64>>());
        assert!(outbox.kept.is_empty());
    }
}
