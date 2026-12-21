// Copyright (c) 2026 Felix Geelhaar. SPDX-License-Identifier: MIT
//
// Independently designed by mote-rs for issue #12. Not derived from rmcp:
// written from the MCP 2026-07-28 Streamable HTTP transport text and RFC 9110
// section 5.3 (a field that is not defined as a list must not be repeated).
// See docs/independent/0002-singleton-http-metadata.md.

use http::HeaderMap;

/// The first of `names` that `headers` carries on more than one field line,
/// even if the values are identical.
///
/// A repeated singleton is ambiguous: an intermediary can act on one value
/// while the server reads another. Admission refuses the request rather than
/// choose. An absent header, and any single value, is left to the rules for
/// that header.
pub(super) fn repeated<'a>(headers: &HeaderMap, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .copied()
        .find(|name| headers.get_all(*name).iter().nth(1).is_some())
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use bytes::Bytes;
    use http::HeaderValue;
    use http_body_util::Empty;

    use super::*;
    use crate::transport::{
        common::server_side_http::ServerSseMessage,
        streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService,
            session::{
                EventId, EventStore, EventStoreError, EventStream, never::NeverSessionManager,
            },
        },
    };

    const NAMES: &[&str] = &["MCP-Protocol-Version", "Last-Event-Id"];

    fn headers(lines: &[(&'static str, &[u8])]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in lines {
            map.append(*name, HeaderValue::from_bytes(value).unwrap());
        }
        map
    }

    #[test]
    fn absent_and_single_values_are_admitted() {
        for lines in [
            &[][..],
            &[("mcp-protocol-version", b"2026-07-28".as_slice())],
            &[("mcp-protocol-version", b""), ("last-event-id", b"\xff")],
        ] {
            assert_eq!(repeated(&headers(lines), NAMES), None);
        }
    }

    #[test]
    fn a_repeated_singleton_is_named_whatever_its_values() {
        for values in [
            [b"2026-07-28".as_slice(), b"2026-07-28"],
            [b"2026-07-28", b"2025-03-26"],
            [b"2025-03-26", b"2026-07-28"],
            [b"", b"2026-07-28"],
            [b"\xff", b"2026-07-28"],
        ] {
            let map = headers(&[
                ("mcp-protocol-version", values[0]),
                ("mcp-protocol-version", values[1]),
            ]);
            assert_eq!(repeated(&map, NAMES), Some("MCP-Protocol-Version"));
        }
    }

    #[test]
    fn other_headers_may_repeat() {
        let map = headers(&[
            ("accept", b"a"),
            ("accept", b"b"),
            ("x-trace", b"1"),
            ("x-trace", b"2"),
        ]);
        assert_eq!(repeated(&map, NAMES), None);
    }

    /// Counts replays, so a test can show a refused GET never reached it.
    #[derive(Default)]
    struct CountingStore(AtomicUsize);

    #[async_trait::async_trait]
    impl EventStore for CountingStore {
        async fn store_event(
            &self,
            _: &str,
            _: &ServerSseMessage,
        ) -> Result<EventId, EventStoreError> {
            unreachable!("a GET stores nothing")
        }

        async fn replay_events_after(&self, _: &str) -> Result<EventStream, EventStoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Box::pin(futures::stream::empty()))
        }
    }

    #[derive(Clone)]
    struct Handler;
    impl crate::ServerHandler for Handler {}

    #[tokio::test]
    async fn get_refuses_repeated_metadata_before_replay() {
        let store = Arc::new(CountingStore::default());
        let service = StreamableHttpService::new(
            || Ok(Handler),
            Arc::new(NeverSessionManager::default().with_event_store(store.clone())),
            StreamableHttpServerConfig::default(),
        );
        let version = ("mcp-protocol-version", "2026-07-28");
        let event = ("last-event-id", "a");
        for (lines, status, replays) in [
            (vec![version, version, event], 400, 0),
            (
                vec![version, ("mcp-protocol-version", "2025-03-26"), event],
                400,
                0,
            ),
            (vec![version, event, ("last-event-id", "b")], 400, 0),
            (vec![version, event, event], 400, 0),
            // Unchanged: single values replay, a missing event id is 405,
            // and a header that is not a singleton may repeat.
            (vec![version], 405, 0),
            (vec![version, event], 200, 1),
            (vec![event, ("x-trace", "1"), ("x-trace", "2")], 200, 2),
        ] {
            let mut request = http::Request::get("http://localhost/mcp")
                .header("host", "localhost")
                .header("accept", "text/event-stream");
            for (name, value) in &lines {
                request = request.header(*name, *value);
            }
            let response = service
                .handle(request.body(Empty::<Bytes>::new()).unwrap())
                .await;
            assert_eq!(response.status().as_u16(), status, "{lines:?}");
            assert_eq!(store.0.load(Ordering::SeqCst), replays, "{lines:?}");
        }
    }
}
