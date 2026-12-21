# Independent slice 2: singleton HTTP metadata admission

- Issue: #12
- Status: integrated in the Streamable HTTP server
- License of the new file: MIT, owned by mote-rs

## Scope

One question about an inbound request: does it carry a single-valued header on
more than one field line? Nothing else moved. The rules for a missing, unknown
or mismatching value stay in the inherited `tower.rs`, with its attribution.

| File | Role | Provenance |
| --- | --- | --- |
| `crates/mote-rs-protocol/src/transport/streamable_http_server/singleton_headers.rs` | The check and its tests | New, MIT |
| `crates/mote-rs-protocol/src/transport/streamable_http_server/tower.rs` | Calls the check in `handle_get` and `handle_post` | Inherited rmcp file, already marked as modified |

## Sources

1. MCP 2026-07-28, Streamable HTTP transport: the client sends one
   `MCP-Protocol-Version` header, and one `Last-Event-ID` to resume.
2. RFC 9110 section 5.3: a field that is not defined as a list must not be
   repeated.

No upstream source, test or comment was copied or backported.

## Contract

| Request | Headers checked | Answer when repeated |
| --- | --- | --- |
| POST | `MCP-Protocol-Version` | 400, JSON-RPC -32020 with the request id |
| GET | `MCP-Protocol-Version`, `Last-Event-ID` | 400, before the event store is read |

Identical repeats are refused too. The check runs before any rule reads a
value, so no first value is chosen. `Mcp-Method`, `Mcp-Name` and
`Mcp-Param-*` already had this rule in `validate_standard_headers`, for the
revisions that define them; it is unchanged. DELETE is answered 405, and this
server keeps no session id.

The Go framework refuses the same repeated headers with the same code
(klarlabs-studio/mcp-go#184). It also refuses a repeated `Mcp-Method` or
`Mcp-Name` on revisions before 2026-07-28, because it compares those headers
with the body on every revision and this server does not.

## Not covered

`Host` and `Origin` are checked by the DNS-rebinding rules, which read the
first value. They are not MCP metadata and are out of scope here.
