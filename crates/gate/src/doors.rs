//! Opens few connections to a server that nobody knows yet.
//!
//! Most servers take all requests over one connection, but the browser only knows that once it has one.
//! Until then, every request opened a connection of its own: a page with 130 pictures from one server
//! greeted it 130 times at once, and all but one of them were for nothing. Here, a few go ahead, as in
//! other browsers. The others wait until one of them is through.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How many go ahead. Other browsers open as many connections to a server that needs one for each
/// request.
const AHEAD: usize = 6;

/// After this time without a request, the connection may be gone. If it isn't, nobody waits.
const FORGET_AFTER: Duration = Duration::from_secs(10);

/// The doors of all servers that the browser asked lately. An open one is a closed semaphore.
#[derive(Default)]
pub struct Doors(Mutex<HashMap<String, (Arc<Semaphore>, Instant)>>);

/// Someone who goes ahead. If this goes away before the door is open, the next one tries.
pub struct Ahead(OwnedSemaphorePermit);

impl Doors {
    /// Waits until a request to this server may start. Returns nothing if the door is open.
    pub async fn enter(&self, server: &str) -> Option<Ahead> {
        let door = {
            let mut doors = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            doors.retain(|_, (door, used)| {
                // Whoever waits at a door still has it.
                now.duration_since(*used) < FORGET_AFTER
                    || !door.is_closed() && Arc::strong_count(door) > 1
            });
            let new = || (Arc::new(Semaphore::new(AHEAD)), now);
            let (door, used) = doors.entry(server.to_owned()).or_insert_with(new);
            *used = now;
            door.clone()
        };
        door.acquire_owned().await.ok().map(Ahead)
    }
}

impl Ahead {
    /// Lets everyone in, because there is a connection now.
    pub fn open(self) {
        self.0.semaphore().close();
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn a_few_go_ahead_and_the_others_follow() {
        let doors = Doors::default();
        // Returns nothing for someone who has to wait.
        let enter = |server| match pin!(doors.enter(server))
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(entered) => Some(entered),
            Poll::Pending => None,
        };
        let mut ahead: Vec<_> = (0..AHEAD).map(|_| enter("a").unwrap().unwrap()).collect();
        assert!(enter("a").is_none(), "too many go ahead");
        assert!(enter("b").unwrap().is_some(), "another server has its own door");
        // One of them failed.
        ahead.pop();
        let next = enter("a").unwrap().unwrap();
        assert!(enter("a").is_none());
        next.open();
        assert!(enter("a").unwrap().is_none(), "the door is open");
        drop(ahead);
        assert!(enter("a").unwrap().is_none());
    }
}
