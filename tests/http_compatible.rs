//! Wire checks for opt-in stateless HTTP compatibility.
#![cfg(feature = "http")]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use axum::{
    Router, ServiceExt,
    body::{Body, to_bytes},
    extract::Request,
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response as AxumResponse},
};
use mote_rs::{
    Server,
    model::ProtocolVersion,
    transport::{
        HttpServerConfig, http_router_compatible, http_router_with_config, serve_http_compatible,
    },
};
use reqwest::Client;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn initialize(version: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
        "protocolVersion":version, "capabilities":{}, "clientInfo":{"name":"legacy-client","version":"1"}
    }})
}

enum Endpoint {
    InProcess(Router),
    Loopback {
        client: Client,
        url: String,
        task: tokio::task::JoinHandle<()>,
    },
}

struct Fixture {
    endpoint: Endpoint,
    stop: CancellationToken,
}

async fn call_router(
    mut router: impl ServiceExt<Request, Response = AxumResponse>,
    request: Request,
) -> AxumResponse {
    router.call(request).await.ok().unwrap()
}

impl Fixture {
    async fn start(router: Router, stop: CancellationToken, loopback: bool) -> Self {
        if !loopback {
            return Self {
                endpoint: Endpoint::InProcess(router),
                stop,
            };
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let shutdown = stop.clone();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        Self::loopback(
            url,
            stop,
            tokio::spawn(async move {
                axum::serve(listener, router)
                    .with_graceful_shutdown(shutdown.cancelled_owned())
                    .await
                    .unwrap();
            }),
        )
    }

    fn loopback(url: String, stop: CancellationToken, task: tokio::task::JoinHandle<()>) -> Self {
        Self {
            endpoint: Endpoint::Loopback {
                client: Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(5))
                    .build()
                    .unwrap(),
                url,
                task,
            },
            stop,
        }
    }

    async fn post(&self, body: &Value, headers: &[(&str, &str)]) -> AxumResponse {
        self.send(Method::POST, body.to_string(), headers).await
    }

    async fn send(&self, method: Method, body: String, headers: &[(&str, &str)]) -> AxumResponse {
        let response = match &self.endpoint {
            Endpoint::Loopback { client, url, .. } => {
                let mut request = client
                    .request(method, url)
                    .header("accept", "application/json, text/event-stream")
                    .header("content-type", "application/json")
                    .body(body);
                for &(name, value) in headers {
                    request = request.header(name, value);
                }
                let response = request.send().await.unwrap();
                let mut result = AxumResponse::builder().status(response.status());
                *result.headers_mut().unwrap() = response.headers().clone();
                result
                    .body(Body::from(response.bytes().await.unwrap()))
                    .unwrap()
            }
            Endpoint::InProcess(router) => {
                let mut request = Request::builder()
                    .method(method)
                    .uri("/mcp")
                    .header("accept", "application/json, text/event-stream")
                    .header("content-type", "application/json");
                for &(name, value) in headers {
                    request = request.header(name, value);
                }
                if !request.headers_ref().unwrap().contains_key("host") {
                    request = request.header("host", "127.0.0.1");
                }
                call_router(router.clone(), request.body(Body::from(body)).unwrap()).await
            }
        };
        assert!(!response.headers().contains_key("mcp-session-id"));
        response
    }

    async fn close(self) {
        self.stop.cancel();
        if let Endpoint::Loopback { task, .. } = self.endpoint {
            tokio::time::timeout(Duration::from_secs(3), task)
                .await
                .unwrap()
                .unwrap();
        }
    }
}

const VERSION: &str = "mcp-protocol-version";
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const MODERN: &str = "2026-07-28";
const FALLBACK: &str = "2025-03-26";
const UNKNOWN: &str = "2029-01-01";

#[derive(Deserialize, JsonSchema)]
struct Echo {
    #[schemars(extend("x-mcp-header" = "Text"))]
    text: String,
}

fn server() -> Server {
    let mut server = Server::new("compatibility", "1");
    server
        .tool("echo")
        .handler(|ctx, input: Echo| async move {
            Ok(json!({
                "text": input.text,
                "version": ctx.protocol_version(),
                "client": ctx.client_info().map(|info| info.name),
                "capabilitiesPresent": ctx.client_capabilities().is_some(),
                "peerInfoPresent": ctx.peer.peer_info().is_some()
            })
            .to_string())
        })
        .unwrap();
    server
}

fn policy(json_response: bool) -> HttpServerConfig {
    let mut policy = HttpServerConfig::default();
    policy.json_response = json_response;
    policy
}

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":2, "method":method, "params":params})
}

fn call() -> Value {
    rpc(
        "tools/call",
        json!({"name":"echo", "arguments":{"text":"hello"}}),
    )
}

fn modern(mut body: Value) -> Value {
    body["params"]["_meta"] = json!({
        META_VERSION: MODERN,
        "io.modelcontextprotocol/clientInfo":{"name":"modern-client","version":"1"},
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    body
}

async fn reply(response: AxumResponse, status: StatusCode, json_response: bool) -> Value {
    let actual_status = response.status();
    let content_type = response.headers()["content-type"]
        .to_str()
        .unwrap()
        .to_owned();
    let body = response_text(response).await;
    assert_eq!(actual_status, status, "{body}");
    if json_response {
        assert_eq!(content_type, "application/json");
        serde_json::from_str(&body).unwrap()
    } else {
        assert_eq!(content_type, "text/event-stream");
        let data = body
            .lines()
            .find_map(|line| line.strip_prefix("data: ").filter(|data| !data.is_empty()))
            .unwrap_or_else(|| panic!("missing SSE data: {body}"));
        serde_json::from_str(data).unwrap()
    }
}

async fn rejected(response: AxumResponse, message: &str) {
    let status = response.status();
    let body = response_text(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains(message), "expected {message:?} in {body}");
}

async fn response_text(response: AxumResponse) -> String {
    let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn tool_output(body: &Value) -> Value {
    serde_json::from_str(body["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn each_older_revision_initializes_and_calls_tools_without_a_session() {
    legacy_exchange(true).await;
}

async fn legacy_exchange(loopback: bool) {
    for json_response in [true, false] {
        let stop = CancellationToken::new();
        let fixture = if loopback {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/mcp", listener.local_addr().unwrap());
            let shutdown = stop.clone();
            let task = tokio::spawn(async move {
                serve_http_compatible(server(), listener, shutdown, policy(json_response))
                    .await
                    .unwrap();
            });
            Fixture::loopback(url, stop, task)
        } else {
            Fixture::start(
                http_router_compatible(server(), stop.child_token(), policy(json_response)),
                stop,
                false,
            )
            .await
        };
        for version in ProtocolVersion::KNOWN_VERSIONS
            .iter()
            .filter(|version| version.has_initialize())
        {
            let version = version.as_str();
            let headers = [(VERSION, version)];
            for init_headers in [[].as_slice(), headers.as_slice()] {
                let body = reply(
                    fixture.post(&initialize(version), init_headers).await,
                    StatusCode::OK,
                    json_response,
                )
                .await;
                assert_eq!(body["result"]["protocolVersion"], version, "{body}");
            }

            let initialized = json!({"jsonrpc":"2.0", "method":"notifications/initialized"});
            for (headers, expected) in [(headers.as_slice(), version), (&[], FALLBACK)] {
                let response = fixture.post(&initialized, headers).await;
                assert_eq!(response.status(), StatusCode::ACCEPTED);
                assert!(response_text(response).await.is_empty());

                let list = reply(
                    fixture.post(&rpc("tools/list", json!({})), headers).await,
                    StatusCode::OK,
                    json_response,
                )
                .await;
                assert_eq!(list["result"]["tools"][0]["name"], "echo", "{list}");

                let result = reply(
                    fixture.post(&call(), headers).await,
                    StatusCode::OK,
                    json_response,
                )
                .await;
                assert_eq!(
                    tool_output(&result),
                    json!({"text":"hello", "version":expected, "client":null,
                           "capabilitiesPresent":false, "peerInfoPresent":false})
                );
            }

            let retired = reply(
                fixture.post(&rpc("tasks/list", json!({})), &headers).await,
                StatusCode::OK,
                json_response,
            )
            .await;
            assert_eq!(retired["error"]["code"], -32601);

            let other = if version == FALLBACK {
                "2025-11-25"
            } else {
                FALLBACK
            };
            rejected(
                fixture
                    .post(&initialize(version), &[(VERSION, other)])
                    .await,
                "does not match",
            )
            .await;
            rejected(
                fixture.post(&call(), &[(VERSION, UNKNOWN)]).await,
                "Unsupported MCP-Protocol-Version",
            )
            .await;
            rejected(
                fixture
                    .post(&call(), &[(VERSION, version), (VERSION, version)])
                    .await,
                "duplicate",
            )
            .await;
            let mut mismatch = call();
            mismatch["params"]["_meta"][META_VERSION] = json!(other);
            rejected(fixture.post(&mismatch, &headers).await, "does not match").await;
        }

        let version_error = "Unsupported MCP-Protocol-Version";
        rejected(
            fixture
                .post(&initialize(UNKNOWN), &[(VERSION, UNKNOWN)])
                .await,
            version_error,
        )
        .await;
        let mut unknown = call();
        unknown["params"]["_meta"][META_VERSION] = json!(UNKNOWN);
        rejected(
            fixture.post(&unknown, &[(VERSION, UNKNOWN)]).await,
            version_error,
        )
        .await;
        rejected(
            fixture
                .post(
                    &call(),
                    &[(VERSION, FALLBACK), ("mcp-method", "tools/list")],
                )
                .await,
            "does not match",
        )
        .await;

        for method in [Method::GET, Method::DELETE] {
            let response = fixture.send(method, String::new(), &[]).await;
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(response.headers()["allow"], "POST");
        }
        fixture.close().await;
    }
}

#[tokio::test]
async fn modern_exchange_and_admission_match_both_routers() {
    modern_exchange(true).await;
}

async fn modern_exchange(loopback: bool) {
    for json_response in [true, false] {
        let stop = CancellationToken::new();
        let current_stop = CancellationToken::new();
        let current = Fixture::start(
            http_router_with_config(server(), current_stop.child_token(), policy(json_response)),
            current_stop,
            loopback,
        )
        .await;
        let compatible = Fixture::start(
            http_router_compatible(server(), stop.child_token(), policy(json_response)),
            stop,
            loopback,
        )
        .await;
        let mut call_headers = vec![
            (VERSION, MODERN),
            ("mcp-method", "tools/call"),
            ("mcp-name", "echo"),
            ("mcp-param-text", "hello"),
        ];
        for (request, headers) in [
            (
                modern(rpc("server/discover", json!({}))),
                [(VERSION, MODERN), ("mcp-method", "server/discover")].as_slice(),
            ),
            (
                modern(rpc("tools/list", json!({}))),
                &[(VERSION, MODERN), ("mcp-method", "tools/list")],
            ),
            (modern(call()), call_headers.as_slice()),
        ] {
            let expected = reply(
                current.post(&request, headers).await,
                StatusCode::OK,
                json_response,
            )
            .await;
            let actual = reply(
                compatible.post(&request, headers).await,
                StatusCode::OK,
                json_response,
            )
            .await;
            assert_eq!(expected, actual);
            match request["method"].as_str().unwrap() {
                "server/discover" => {
                    assert_eq!(actual["result"]["supportedVersions"], json!([MODERN]))
                }
                "tools/call" => assert_eq!(tool_output(&actual)["client"], "modern-client"),
                _ => assert_eq!(actual["result"]["tools"][0]["name"], "echo"),
            }
        }

        for fixture in [&current, &compatible] {
            rejected(
                fixture.post(&modern(call()), &call_headers[1..]).await,
                "Missing MCP-Protocol-Version",
            )
            .await;
            rejected(
                fixture.post(&call(), &call_headers).await,
                "required fields",
            )
            .await;
            let mut missing_capabilities = modern(call());
            missing_capabilities["params"]["_meta"]
                .as_object_mut()
                .unwrap()
                .remove("io.modelcontextprotocol/clientCapabilities");
            rejected(
                fixture.post(&missing_capabilities, &call_headers).await,
                "clientCapabilities",
            )
            .await;
        }
        call_headers[3].1 = "wrong";
        for fixture in [&current, &compatible] {
            rejected(
                fixture.post(&modern(call()), &call_headers).await,
                "does not match",
            )
            .await;
        }
        rejected(
            compatible
                .post(&modern(call()), &[(VERSION, FALLBACK)])
                .await,
            "does not match",
        )
        .await;
        rejected(
            compatible
                .post(&rpc("server/discover", json!({"unknown":true})), &[])
                .await,
            "Missing MCP-Protocol-Version",
        )
        .await;
        current.close().await;
        compatible.close().await;
    }
}

async fn require_bearer(request: Request, next: Next) -> AxumResponse {
    if request
        .headers()
        .get("authorization")
        .is_some_and(|value| value == "Bearer local-test")
    {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, [("www-authenticate", "Bearer")]).into_response()
    }
}

#[tokio::test]
async fn host_auth_runs_before_transport_admission() {
    auth_admission(true).await;
}

async fn auth_admission(loopback: bool) {
    let stop = CancellationToken::new();
    let mut policy = policy(true);
    policy.allowed_origins = Some(vec!["https://app.example:443".into()]);
    policy.max_request_body_bytes = 1024;
    let router = http_router_compatible(server(), stop.child_token(), policy)
        .layer(middleware::from_fn(require_bearer));
    let fixture = Fixture::start(router, stop, loopback).await;
    for (request, headers) in [
        (initialize("2025-11-25"), [].as_slice()),
        (
            modern(rpc("server/discover", json!({}))),
            &[(VERSION, MODERN), ("mcp-method", "server/discover")],
        ),
        (call(), &[(VERSION, "2025-11-25")]),
        (
            modern(call()),
            &[
                (VERSION, MODERN),
                ("mcp-method", "tools/call"),
                ("mcp-name", "echo"),
                ("mcp-param-text", "hello"),
            ],
        ),
    ] {
        let mut oversized = request.clone();
        oversized["params"]["padding"] = json!("x".repeat(2048));
        for (body, extra, status) in [
            (
                &request,
                Some(("host", "other.example")),
                StatusCode::FORBIDDEN,
            ),
            (
                &request,
                Some(("origin", "https://other.example")),
                StatusCode::FORBIDDEN,
            ),
            (&oversized, None, StatusCode::PAYLOAD_TOO_LARGE),
        ] {
            let mut attempted = headers.to_vec();
            attempted.extend(extra);
            attempted.extend([(VERSION, UNKNOWN), (VERSION, UNKNOWN)]);
            let response = fixture.post(body, &attempted).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(response.headers()["www-authenticate"], "Bearer");
            attempted.push(("authorization", "Bearer local-test"));
            let response = fixture.post(body, &attempted).await;
            assert_eq!(response.status(), status);
        }

        let response = fixture.post(&request, headers).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
        let mut authenticated = headers.to_vec();
        authenticated.push(("authorization", "Bearer local-test"));
        let response = fixture.post(&request, &authenticated).await;
        assert!(
            reply(response, StatusCode::OK, true)
                .await
                .get("result")
                .is_some()
        );
    }
    fixture.close().await;
}

#[tokio::test]
async fn compatibility_exchanges_through_the_router_in_process() {
    tokio::time::timeout(Duration::from_secs(5), async {
        legacy_exchange(false).await;
        modern_exchange(false).await;
        auth_admission(false).await;
    })
    .await
    .unwrap();
}
