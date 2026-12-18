use anyhow::Result;
use proto::WireMessage;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

pub trait Transport: Send + Sync {
    fn connect(&self, peer_id: &str) -> Result<Box<dyn Connection>>;
}

pub trait Connection: Send {
    fn send(&mut self, message: &WireMessage) -> Result<()>;
    fn receive(&mut self) -> Result<Option<WireMessage>>;
}

#[derive(Clone, Default)]
pub struct MemoryTransport {
    queues: Arc<Mutex<VecDeque<WireMessage>>>,
    notify: Arc<Notify>,
}

impl Transport for MemoryTransport {
    fn connect(&self, _peer_id: &str) -> Result<Box<dyn Connection>> {
        Ok(Box::new(MemoryConnection {
            queues: self.queues.clone(),
            notify: self.notify.clone(),
        }))
    }
}

struct MemoryConnection {
    queues: Arc<Mutex<VecDeque<WireMessage>>>,
    notify: Arc<Notify>,
}

impl Connection for MemoryConnection {
    fn send(&mut self, message: &WireMessage) -> Result<()> {
        self.queues.lock().unwrap().push_back(message.clone());
        self.notify.notify_waiters();
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<WireMessage>> {
        Ok(self.queues.lock().unwrap().pop_front())
    }
}
