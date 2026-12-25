//! PHOENIX PATCH: which peer is called next, and how long a call may keep a place.
//!
//! Only so many peers are called or connected at once. Trackers hand out many addresses
//! nobody answers at, often dozens of ports of one machine. With upstream's plain limit
//! they took every place for the 10 s a connection may take, while peers that would have
//! answered at once stood in line. So:
//! - machines we have no call with go first, more ports of the same machine after them;
//! - a call without an answer after [`GIVES_WAY_AFTER`] makes room when others wait.

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use parking_lot::Mutex;
use tokio::sync::{AcquireError, Notify, OwnedSemaphorePermit, Semaphore};

/// Long enough for a lost first packet (sent again after 1 s) and for uTP, which is tried
/// 1 s after TCP.
const GIVES_WAY_AFTER: Duration = Duration::from_secs(2);

/// Addresses waiting for a call.
#[derive(Default)]
pub(crate) struct DialQueue {
    new: VecDeque<SocketAddr>,
    /// Gave way before: only called when no new address waits.
    again: VecDeque<SocketAddr>,
}

impl DialQueue {
    pub fn push(&mut self, addr: SocketAddr) {
        self.new.push_back(addr);
    }

    pub fn push_again(&mut self, addr: SocketAddr) {
        self.again.push_back(addr);
    }

    pub fn is_empty(&self) -> bool {
        self.new.is_empty() && self.again.is_empty()
    }

    /// Takes the address whose machine is the least `busy`, the longest waiting of those.
    fn pop(&mut self, busy: &HashMap<IpAddr, usize>) -> Option<SocketAddr> {
        let queue = if self.new.is_empty() {
            &mut self.again
        } else {
            &mut self.new
        };
        let mut best: Option<(usize, usize)> = None;
        for (i, addr) in queue.iter().enumerate() {
            let n = busy.get(&addr.ip()).copied().unwrap_or(0);
            if best.is_none_or(|(least, _)| n < least) {
                best = Some((n, i));
            }
            if n == 0 {
                break;
            }
        }
        queue.remove(best?.1)
    }
}

struct Shared {
    places: Arc<Semaphore>,
    /// A new address waits for a place.
    wanted: Notify,
    /// Calls and connections of each machine.
    busy: Mutex<HashMap<IpAddr, usize>>,
}

/// The places for calls and connections.
#[derive(Clone)]
pub(crate) struct DialSlots(Arc<Shared>);

/// One peer's place, free again when dropped.
pub(crate) struct Place {
    _permit: OwnedSemaphorePermit,
    ip: IpAddr,
    shared: Arc<Shared>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut busy = self.shared.busy.lock();
        if let Some(n) = busy.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                busy.remove(&self.ip);
            }
        }
    }
}

impl DialSlots {
    pub fn new(places: usize) -> Self {
        Self(Arc::new(Shared {
            places: Arc::new(Semaphore::new(places)),
            wanted: Notify::new(),
            busy: Mutex::default(),
        }))
    }

    fn place(&self, permit: OwnedSemaphorePermit, ip: IpAddr) -> Place {
        *self.0.busy.lock().entry(ip).or_default() += 1;
        Place {
            _permit: permit,
            ip,
            shared: self.0.clone(),
        }
    }

    /// A place for a peer that called us, if one is free.
    pub fn try_take(&self, addr: SocketAddr) -> Option<Place> {
        let permit = self.0.places.clone().try_acquire_owned().ok()?;
        Some(self.place(permit, addr.ip()))
    }

    /// Waits for a place for one of `queue`. For a new address a late call gives way.
    /// Can be dropped and called again at any time.
    pub async fn free_place(
        &self,
        queue: &DialQueue,
    ) -> Result<OwnedSemaphorePermit, AcquireError> {
        if let Ok(permit) = self.0.places.clone().try_acquire_owned() {
            return Ok(permit);
        }
        if !queue.new.is_empty() {
            self.0.wanted.notify_one();
        }
        self.0.places.clone().acquire_owned().await
    }

    /// Gives the place to the next address of `queue`.
    pub fn next(
        &self,
        queue: &mut DialQueue,
        permit: OwnedSemaphorePermit,
    ) -> Option<(SocketAddr, Place)> {
        let addr = queue.pop(&self.0.busy.lock())?;
        Some((addr, self.place(permit, addr.ip())))
    }

    /// Returns when a call that has no answer yet should make room for another address.
    pub async fn gives_way(&self) {
        tokio::time::sleep(GIVES_WAY_AFTER).await;
        loop {
            self.0.wanted.notified().await;
            if self.0.places.available_permits() == 0 {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{FutureExt, StreamExt, stream::FuturesUnordered};

    fn addr(machine: u8, port: u16) -> SocketAddr {
        SocketAddr::from(([10, 0, 0, machine], port))
    }

    /// What `call` gives, or a failure instead of a test that never ends.
    async fn soon<T>(call: impl Future<Output = T>) -> T {
        tokio::time::timeout(GIVES_WAY_AFTER * 10, call)
            .await
            .expect("nothing happened")
    }

    async fn next(slots: &DialSlots, queue: &mut DialQueue) -> (SocketAddr, Place) {
        let permit = soon(slots.free_place(queue)).await.unwrap();
        slots.next(queue, permit).unwrap()
    }

    #[tokio::test]
    async fn more_ports_of_one_machine_wait_for_other_machines() {
        let slots = DialSlots::new(10);
        let mut queue = DialQueue::default();
        for a in [addr(1, 1), addr(1, 2), addr(1, 3), addr(2, 1), addr(3, 1)] {
            queue.push(a);
        }
        let mut order = Vec::new();
        let mut places = Vec::new();
        while !queue.is_empty() {
            let (a, place) = next(&slots, &mut queue).await;
            order.push(a);
            places.push(place);
        }
        assert_eq!(
            order,
            [addr(1, 1), addr(2, 1), addr(3, 1), addr(1, 2), addr(1, 3)]
        );

        // A machine whose calls ended counts as new again.
        places.clear();
        queue.push(addr(1, 4));
        queue.push(addr(2, 4));
        assert_eq!(next(&slots, &mut queue).await.0, addr(1, 4));
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_call_gives_way_only_to_a_new_address() {
        let slots = DialSlots::new(1);
        let mut queue = DialQueue::default();
        queue.push(addr(1, 1));
        let (_, place) = next(&slots, &mut queue).await;
        let start = tokio::time::Instant::now();
        let mut call = std::pin::pin!(slots.gives_way());

        // Nobody waits: it may take its time.
        assert!(
            tokio::time::timeout(GIVES_WAY_AFTER * 2, &mut call)
                .await
                .is_err()
        );
        // One that gave way before has to wait for the end of the call.
        queue.push_again(addr(2, 1));
        assert!(slots.free_place(&queue).now_or_never().is_none());
        assert!(call.as_mut().now_or_never().is_none());

        queue.push(addr(3, 1));
        assert!(slots.free_place(&queue).now_or_never().is_none());
        soon(call.as_mut()).await;
        assert_eq!(start.elapsed(), GIVES_WAY_AFTER * 2);
        drop(place);
        assert_eq!(next(&slots, &mut queue).await.0, addr(3, 1));
        assert_eq!(next(&slots, &mut queue).await.0, addr(2, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_call_keeps_its_place_for_a_while() {
        let slots = DialSlots::new(1);
        let mut queue = DialQueue::default();
        queue.push(addr(1, 1));
        queue.push(addr(2, 1));
        let _place = next(&slots, &mut queue).await.1;
        let start = tokio::time::Instant::now();
        assert!(slots.free_place(&queue).now_or_never().is_none());
        soon(slots.gives_way()).await;
        assert_eq!(start.elapsed(), GIVES_WAY_AFTER);
    }

    #[tokio::test(start_paused = true)]
    async fn one_address_that_waits_ends_one_call() {
        let slots = DialSlots::new(3);
        let mut queue = DialQueue::default();
        for m in 1..=3 {
            queue.push(addr(m, 1));
        }
        let mut places = Vec::new();
        for _ in 0..3 {
            places.push(next(&slots, &mut queue).await.1);
        }
        let mut calls: FuturesUnordered<_> = (0..3).map(|_| slots.gives_way()).collect();
        queue.push(addr(4, 1));
        assert!(slots.free_place(&queue).now_or_never().is_none());
        soon(calls.next()).await;
        let more = tokio::time::timeout(GIVES_WAY_AFTER * 3, calls.next()).await;
        assert!(more.is_err());
    }
}
