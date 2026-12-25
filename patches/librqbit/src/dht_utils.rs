use std::{collections::HashSet, net::SocketAddr, sync::Arc};

use anyhow::Context;
use buffers::ByteBufOwned;
use futures::{Stream, StreamExt, stream::FuturesUnordered};
use librqbit_core::torrent_metainfo::TorrentMetaV1Info;
use tracing::{Instrument, debug, debug_span};

use crate::{
    dial_slots::{DialQueue, DialSlots},
    peer_connection::PeerConnectionOptions, peer_info_reader, spawn_utils::BlockingSpawner,
    stream_connect::StreamConnector,
};
use librqbit_core::hash_id::Id20;

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ReadMetainfoResult<Rx> {
    Found {
        info: TorrentMetaV1Info<ByteBufOwned>,
        info_bytes: ByteBufOwned,
        rx: Rx,
        /// PHOENIX PATCH: the best first: who sent the details, who may still answer, and
        /// at the end who did not.
        seen: Vec<SocketAddr>,
    },
    ChannelClosed {
        #[allow(dead_code)]
        seen: HashSet<SocketAddr>,
    },
}

pub async fn read_metainfo_from_peer_receiver<A: Stream<Item = SocketAddr> + Unpin>(
    peer_id: Id20,
    info_hash: Id20,
    initial_addrs: Vec<SocketAddr>,
    addrs_stream: A,
    peer_connection_options: Option<PeerConnectionOptions>,
    connector: Arc<StreamConnector>,
    client_name_and_version: String,
) -> ReadMetainfoResult<A> {
    let mut seen = HashSet::<SocketAddr>::new();
    let mut addrs = addrs_stream;

    // PHOENIX PATCH: `DialSlots` instead of a plain limit, see there.
    let slots = DialSlots::new(128);
    let mut queue = DialQueue::default();
    let mut order = Vec::new();
    let mut silent = HashSet::<SocketAddr>::new();

    let read_info_guarded = |addr, place| {
        let slots = &slots;
        let connector = connector.clone();
        let client_name_and_version = client_name_and_version.clone();
        async move {
            let ret = peer_info_reader::read_metainfo_from_peer(
                addr,
                peer_id,
                info_hash,
                peer_connection_options,
                // This shouldn't be called anyway as we aren't reading/writing to disk, so it's
                // ok not to use a shared one.
                BlockingSpawner::new(1),
                connector,
                client_name_and_version,
                slots,
            )
            .instrument(debug_span!("read_metainfo_from_peer", ?addr))
            .await
            .with_context(|| format!("error reading metainfo from {addr}"));
            drop(place);
            (addr, ret)
        }
    };

    let mut unordered = FuturesUnordered::new();

    for a in initial_addrs {
        if seen.insert(a) {
            order.push(a);
            queue.push(a);
        }
    }

    let mut addrs_completed = false;

    loop {
        if addrs_completed && unordered.is_empty() && queue.is_empty() {
            return ReadMetainfoResult::ChannelClosed { seen };
        }

        tokio::select! {
            permit = slots.free_place(&queue), if !queue.is_empty() => {
                // Never closed.
                if let Ok(permit) = permit
                    && let Some((addr, place)) = slots.next(&mut queue, permit)
                {
                    unordered.push(read_info_guarded(addr, place));
                }
            }

            done = unordered.next(), if !unordered.is_empty() => {
                match done {
                    Some((addr, Ok((info, info_bytes)))) => {
                        silent.remove(&addr);
                        order.sort_by_key(|a| (*a != addr, silent.contains(a)));
                        return ReadMetainfoResult::Found { info, info_bytes, seen: order, rx: addrs };
                    }
                    Some((addr, Err(e))) => {
                        debug!("{:#}", e);
                        silent.insert(addr);
                        if matches!(e.downcast_ref(), Some(crate::Error::GaveWay)) {
                            queue.push_again(addr);
                        }
                    },
                    None => unreachable!()
                }
            }

            next_addr = addrs.next(), if !addrs_completed => {
                match next_addr {
                    Some(addr) => {
                        if seen.insert(addr) {
                            order.push(addr);
                            queue.push(addr);
                        }
                        continue;
                    },
                    None => {
                        addrs_completed = true;
                    },
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use dht::{DhtBuilder, Id20};
    use librqbit_core::peer_id::generate_peer_id;

    use super::*;
    use std::{
        str::FromStr,
        sync::{Arc, Once},
    };

    static LOG_INIT: Once = Once::new();

    fn init_logging() {
        #[allow(unused_must_use)]
        LOG_INIT.call_once(|| {
            // pretty_env_logger::try_init();
        })
    }

    #[tokio::test]
    #[ignore]
    async fn read_metainfo_from_dht() {
        init_logging();

        let info_hash = Id20::from_str("0123456789abcdef0123456789abcdef01234567").unwrap(); // PHOENIX PATCH: placeholder hash
        let dht = DhtBuilder::new().await.unwrap();

        let peer_rx = dht.get_peers(info_hash, None);
        let peer_id = generate_peer_id(b"-xx1234-");
        match read_metainfo_from_peer_receiver(
            peer_id,
            info_hash,
            Vec::new(),
            peer_rx,
            None,
            Arc::new(StreamConnector::new(Default::default()).await.unwrap()),
            crate::client_name_and_version().to_owned(),
        )
        .await
        {
            ReadMetainfoResult::Found { info, .. } => dbg!(info),
            ReadMetainfoResult::ChannelClosed { .. } => todo!("should not have happened"),
        };
    }
}
