use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use lanprint_core::{
    crypto, AuthRequest, AuthResponse, CloudConnectRequest, CloudConnectResponse, ErrorResponse,
    InfoResponse, PrintResult, PrinterPreferences, PrinterTokenRequest, PrinterTokenResponse,
    PrintersResponse, RelayFrame, ScanRequest, SealedRequest, SealedResponse, SharedPrinter,
    E2E_HEADER, E2E_META_HEADER, E2E_METHOD, E2E_VERSION,
};
use serde::de::DeserializeOwned;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tracing::debug;

use std::sync::OnceLock;

use crate::error::{AppError, Result};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK: usize = 256 * 1024;

static IDENTITY: OnceLock<(String, String)> = OnceLock::new();

/// Remember this device's identity so every host request can carry it. The
/// host uses it for the activity log.
pub fn set_identity(device_id: &str, device_name: &str) {
    let _ = IDENTITY.set((device_id.to_string(), device_name.to_string()));
}

fn with_identity<'a>(headers: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut all = headers.to_vec();
    if let Some((id, name)) = IDENTITY.get() {
        all.push(("x-lanprint-device-id", id.as_str()));
        all.push(("x-lanprint-device-name", name.as_str()));
    }
    all
}

#[derive(Clone, Debug)]
pub enum HostLink {
    /// Direct LAN/HTTP connection.
    Lan { base: String },
    /// Cloud bridge connection. A WebSocket is opened for each request; every
    /// payload is sealed end-to-end with a key derived from the host access
    /// code, so the bridge only sees opaque frames.
    Cloud {
        server: String,
        share_code: String,
        key: Vec<u8>,
    },
}

impl HostLink {
    pub fn lan(address: &str, port: u16, https: bool) -> Self {
        let host = if address.contains(':') && !address.starts_with('[') {
            format!("[{address}]")
        } else {
            address.to_string()
        };
        Self::Lan {
            base: format!(
                "{}://{}:{}",
                if https { "https" } else { "http" },
                host,
                port
            ),
        }
    }

    pub fn cloud(server: &str, share_code: &str) -> Self {
        Self::cloud_with_key(server, share_code, Vec::new())
    }

    pub fn cloud_with_key(server: &str, share_code: &str, key: Vec<u8>) -> Self {
        Self::Cloud {
            server: server.trim_end_matches('/').to_string(),
            share_code: share_code.to_string(),
            key,
        }
    }

    /// Install the relay key once the host's salt has been learned.
    pub fn set_key(&mut self, key: Vec<u8>) {
        if let Self::Cloud { key: current, .. } = self {
            *current = key;
        }
    }

    pub async fn info(&self, http: &reqwest::Client) -> Result<InfoResponse> {
        let bytes = self
            .request(http, "GET", "/api/v1/info", &[], Vec::new())
            .await?;
        parse_json(&bytes)
    }

    pub async fn auth(
        &self,
        http: &reqwest::Client,
        password: &str,
        device_id: &str,
        device_name: &str,
    ) -> Result<AuthResponse> {
        let password = password.trim_end_matches(['\r', '\n']);
        let body = serde_json::to_vec(&AuthRequest {
            password: password.to_string(),
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
        })?;
        let bytes = self
            .request(
                http,
                "POST",
                "/api/v1/auth",
                &[("content-type", "application/json")],
                body,
            )
            .await?;
        parse_json(&bytes)
    }

    pub async fn printers(
        &self,
        http: &reqwest::Client,
        token: &str,
    ) -> Result<Vec<SharedPrinter>> {
        let bytes = self
            .request(
                http,
                "GET",
                "/api/v1/printers",
                &[("authorization", &format!("Bearer {token}"))],
                Vec::new(),
            )
            .await?;
        let resp: PrintersResponse = parse_json(&bytes)?;
        Ok(resp.printers)
    }

    pub async fn printer_token(
        &self,
        http: &reqwest::Client,
        host_token: &str,
        printer: &str,
        password: &str,
        device_id: &str,
        device_name: &str,
    ) -> Result<PrinterTokenResponse> {
        let password = password.trim_end_matches(['\r', '\n']);
        let body = serde_json::to_vec(&PrinterTokenRequest {
            password: password.to_string(),
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
        })?;
        let path = format!("/api/v1/printers/{}/token", url_encode(printer));
        let bytes = self
            .request(
                http,
                "POST",
                &path,
                &[
                    ("authorization", &format!("Bearer {host_token}")),
                    ("content-type", "application/json"),
                ],
                body,
            )
            .await?;
        parse_json(&bytes)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn print(
        &self,
        http: &reqwest::Client,
        token: &str,
        printer: &str,
        data: Vec<u8>,
        content_type: &str,
        filename: &str,
        prefs: &PrinterPreferences,
    ) -> Result<PrintResult> {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_vec(prefs).map_err(|e| AppError::Network(e.to_string()))?);
        let path = format!("/api/v1/printers/{}/jobs", url_encode(printer));
        let bytes = self
            .request(
                http,
                "POST",
                &path,
                &[
                    ("x-lanprint-token", token),
                    ("content-type", content_type),
                    ("x-lanprint-filename", &url_encode(filename)),
                    ("x-lanprint-preferences", &encoded),
                ],
                data,
            )
            .await?;
        parse_json(&bytes)
    }

    pub async fn scan(
        &self,
        http: &reqwest::Client,
        token: &str,
        printer: &str,
        request: &ScanRequest,
    ) -> Result<Vec<u8>> {
        let body = serde_json::to_vec(request)?;
        let path = format!("/api/v1/printers/{}/scan", url_encode(printer));
        self.request(
            http,
            "POST",
            &path,
            &[
                ("x-lanprint-token", token),
                ("content-type", "application/json"),
            ],
            body,
        )
        .await
    }

    async fn request(
        &self,
        http: &reqwest::Client,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let headers = with_identity(headers);
        match self {
            Self::Lan { base } => {
                let url = format!("{base}{path}");
                let method = reqwest::Method::from_bytes(method.as_bytes())
                    .map_err(|e| AppError::Network(e.to_string()))?;
                let mut req = http.request(method, &url).body(body);
                for (k, v) in &headers {
                    req = req.header(*k, *v);
                }
                let resp = tokio::time::timeout(REQUEST_TIMEOUT, req.send())
                    .await
                    .map_err(|_| AppError::Network("request timed out".into()))??;
                let status = resp.status();
                let bytes = resp.bytes().await?.to_vec();
                if !status.is_success() {
                    return Err(error_from_body(status.as_u16(), &bytes));
                }
                Ok(bytes)
            }
            Self::Cloud {
                server,
                share_code,
                key,
            } => cloud_request(server, share_code, key, method, path, &headers, body).await,
        }
    }
}

fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| {
        AppError::Network(format!(
            "invalid response: {e} ({})",
            String::from_utf8_lossy(bytes)
                .chars()
                .take(200)
                .collect::<String>()
        ))
    })
}

fn error_from_body(status: u16, bytes: &[u8]) -> AppError {
    if let Ok(err) = serde_json::from_slice::<ErrorResponse>(bytes) {
        return AppError::Network(format!("{status}: {}", err.message));
    }
    AppError::Network(format!("{status}: {}", String::from_utf8_lossy(bytes)))
}

pub fn url_encode(value: &str) -> String {
    urlencoding::encode(value).into_owned()
}

fn is_public_path(method: &str, path: &str) -> bool {
    method.eq_ignore_ascii_case("GET") && matches!(path, "/api/v1/info" | "/api/v1/health")
}

fn sealed_marker(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .any(|(name, value)| name.eq_ignore_ascii_case(E2E_HEADER) && value == "1")
}

fn sealed_meta(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(E2E_META_HEADER))
        .map(|(_, value)| value.as_str())
}

async fn cloud_request(
    server: &str,
    share_code: &str,
    key: &[u8],
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Result<Vec<u8>> {
    let public = is_public_path(method, path);
    if key.is_empty() && !public {
        return Err(AppError::Auth("e2e_key_missing".into()));
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(AppError::from)?;
    let url = format!("{server}/api/v1/clients/connect");
    let resp = http
        .post(&url)
        .json(&CloudConnectRequest {
            share_code: share_code.to_string(),
            device_id: String::new(),
        })
        .send()
        .await
        .map_err(|e| AppError::Cloud(format!("bridge unreachable: {e}")))?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.unwrap_or_default();
        return Err(error_from_body(status, &bytes));
    }
    let connect: CloudConnectResponse = resp
        .json()
        .await
        .map_err(|e| AppError::Cloud(format!("invalid bridge response: {e}")))?;

    let ws_base = server
        .replace("https://", "wss://")
        .replace("http://", "ws://");
    let ws_url = format!(
        "{ws_base}/ws/client?token={}",
        url_encode(&connect.session_token)
    );
    let mut request = ws_url
        .into_client_request()
        .map_err(|e| AppError::Cloud(format!("invalid bridge URL: {e}")))?;
    request.headers_mut().insert(
        "user-agent",
        "lanPrint/2"
            .parse()
            .map_err(|_| AppError::Cloud("header".into()))?,
    );
    let (mut socket, _) = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async(request),
    )
    .await
    .map_err(|_| AppError::Cloud("bridge websocket timed out".into()))?
    .map_err(|e| AppError::Cloud(format!("bridge websocket failed: {e}")))?;

    let hello = RelayFrame::Hello {
        role: "client".into(),
        device_id: String::new(),
        name: "lanPrint client".into(),
    };
    socket
        .send(Message::Text(serde_json::to_string(&hello)?.into()))
        .await
        .map_err(|e| AppError::Cloud(e.to_string()))?;

    let request_sealed = !key.is_empty() && !public;
    let id = rand::random::<u64>();
    let header = if request_sealed {
        let meta = SealedRequest {
            version: E2E_VERSION,
            timestamp: chrono::Utc::now().timestamp(),
            method: method.to_string(),
            path: path.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            content_length: body.len() as u64,
        };
        let sealed = crypto::seal(
            key,
            &crypto::request_meta_aad(id),
            &serde_json::to_vec(&meta)?,
        )
        .map_err(|e| AppError::Cloud(format!("encrypt request: {e}")))?;
        RelayFrame::Request {
            id,
            method: E2E_METHOD.to_string(),
            path: "/".to_string(),
            headers: vec![(E2E_META_HEADER.to_string(), base64_encode(&sealed))],
            content_length: 0,
        }
    } else {
        RelayFrame::Request {
            id,
            method: method.to_string(),
            path: path.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            content_length: body.len() as u64,
        }
    };
    socket
        .send(Message::Text(serde_json::to_string(&header)?.into()))
        .await
        .map_err(|e| AppError::Cloud(e.to_string()))?;
    let seal_chunk = |seq: u32, chunk: &[u8], last: bool| -> Result<String> {
        if request_sealed {
            let sealed = crypto::seal(key, &crypto::request_chunk_aad(id, seq, last), chunk)
                .map_err(|e| AppError::Cloud(format!("encrypt request: {e}")))?;
            Ok(base64_encode(&sealed))
        } else {
            Ok(base64_encode(chunk))
        }
    };
    if body.is_empty() {
        let frame = RelayFrame::RequestChunk {
            id,
            data: seal_chunk(0, b"", true)?,
            last: true,
        };
        socket
            .send(Message::Text(serde_json::to_string(&frame)?.into()))
            .await
            .map_err(|e| AppError::Cloud(e.to_string()))?;
    } else {
        for (seq, chunk) in body.chunks(CHUNK).enumerate() {
            let last = (seq + 1) * CHUNK >= body.len();
            let frame = RelayFrame::RequestChunk {
                id,
                data: seal_chunk(seq as u32, chunk, last)?,
                last,
            };
            socket
                .send(Message::Text(serde_json::to_string(&frame)?.into()))
                .await
                .map_err(|e| AppError::Cloud(e.to_string()))?;
        }
    }

    let mut response_status = 0u16;
    let mut response_body = Vec::new();
    let mut response_sealed = false;
    let mut response_expected = 0u64;
    let mut response_seq = 0u32;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(AppError::Cloud("bridge request timed out".into()));
        }
        let msg = tokio::time::timeout(remaining, socket.next())
            .await
            .map_err(|_| AppError::Cloud("bridge request timed out".into()))?;
        let Some(msg) = msg else {
            return Err(AppError::Cloud("bridge disconnected".into()));
        };
        let msg = msg.map_err(|e| AppError::Cloud(e.to_string()))?;
        let Message::Text(text) = msg else {
            continue;
        };
        let frame: RelayFrame = match serde_json::from_str(text.as_str()) {
            Ok(frame) => frame,
            Err(err) => {
                debug!("ignoring malformed bridge frame: {err}");
                continue;
            }
        };
        match frame {
            RelayFrame::Response {
                id: rid,
                status,
                headers: rheaders,
                ..
            } if rid == id => {
                if sealed_marker(&rheaders) {
                    let Some(blob) = sealed_meta(&rheaders) else {
                        return Err(AppError::Cloud("encrypted response has no metadata".into()));
                    };
                    let sealed = base64_decode(blob)?;
                    let opened = crypto::open(key, &crypto::response_meta_aad(id), &sealed)
                        .map_err(|e| AppError::Cloud(format!("decrypt response: {e}")))?;
                    let meta: SealedResponse = serde_json::from_slice(&opened)
                        .map_err(|e| AppError::Cloud(format!("invalid response metadata: {e}")))?;
                    response_status = meta.status;
                    response_expected = meta.content_length;
                    response_sealed = true;
                } else if request_sealed {
                    return Err(AppError::Cloud(
                        "bridge response was not end-to-end encrypted".into(),
                    ));
                } else {
                    response_status = status;
                }
            }
            RelayFrame::ResponseChunk {
                id: rid,
                data,
                last,
            } if rid == id => {
                let bytes = if response_sealed {
                    let sealed = base64_decode(&data)?;
                    let opened = crypto::open(
                        key,
                        &crypto::response_chunk_aad(id, response_seq, last),
                        &sealed,
                    )
                    .map_err(|e| AppError::Cloud(format!("decrypt response chunk: {e}")))?;
                    response_seq = response_seq.wrapping_add(1);
                    opened
                } else {
                    base64_decode(&data)?
                };
                response_body.extend(bytes);
                if last {
                    break;
                }
            }
            RelayFrame::Error {
                id: rid,
                status,
                message,
            } if rid == id => {
                if message == "e2e_invalid_key" {
                    return Err(AppError::Auth("e2e_key_invalid".into()));
                }
                if message == "e2e_required" {
                    return Err(AppError::Cloud("e2e_required".into()));
                }
                return Err(AppError::Cloud(format!("{status}: {message}")));
            }
            RelayFrame::Ping { ts } => {
                let pong = RelayFrame::Pong { ts };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&pong)?.into()))
                    .await;
            }
            _ => {}
        }
    }
    let _ = socket.close(None).await;
    if request_sealed && !response_sealed {
        return Err(AppError::Cloud(
            "host responded without end-to-end encryption".into(),
        ));
    }
    if response_sealed && response_body.len() as u64 != response_expected {
        return Err(AppError::Cloud(
            "encrypted response was truncated or altered".into(),
        ));
    }
    if !(200..300).contains(&response_status) {
        return Err(AppError::Network(format!(
            "bridge upstream returned {response_status}: {}",
            String::from_utf8_lossy(&response_body)
        )));
    }
    Ok(response_body)
}

pub fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn base64_decode(data: &str) -> Result<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| AppError::Cloud(format!("invalid chunk: {e}")))
}

pub fn device_uri(host: &str, port: u16, printer: &str, token: &str) -> String {
    format!(
        "lanprint://{host}:{port}/{}?token={}",
        url_encode(printer),
        url_encode(token)
    )
}

pub fn cloud_device_uri(
    server: &str,
    share_code: &str,
    printer: &str,
    token: &str,
    key: &str,
) -> String {
    format!(
        "lanprint-cloud://bridge?server={}&code={}&printer={}&token={}&key={}",
        url_encode(server),
        url_encode(share_code),
        url_encode(printer),
        url_encode(token),
        url_encode(key)
    )
}

pub fn parse_cloud_device_uri(uri: &str) -> Option<(String, String, String, String, String)> {
    let query = uri.strip_prefix("lanprint-cloud://bridge?")?;
    let mut server = None;
    let mut code = None;
    let mut printer = None;
    let mut token = None;
    let mut key = None;
    for (item, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match item.as_ref() {
            "server" => server = Some(value.into_owned()),
            "code" => code = Some(value.into_owned()),
            "printer" => printer = Some(value.into_owned()),
            "token" => token = Some(value.into_owned()),
            "key" => key = Some(value.into_owned()),
            _ => {}
        }
    }
    Some((server?, code?, printer?, token?, key.unwrap_or_default()))
}

pub fn parse_device_uri(uri: &str) -> Option<(String, u16, String, String)> {
    let rest = uri.strip_prefix("lanprint://")?;
    let (authority, tail) = rest.split_once('/')?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (authority.to_string(), lanprint_core::DEFAULT_API_PORT),
    };
    let (printer, token) = tail.split_once("?token=")?;
    let printer = url_decode(printer);
    let token = url_decode(token);
    Some((host, port, printer, token))
}

fn url_decode(value: &str) -> String {
    urlencoding::decode(value)
        .map(|v| v.into_owned())
        .unwrap_or_else(|_| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::{cloud_device_uri, parse_cloud_device_uri, parse_device_uri};

    #[test]
    fn lan_uri_roundtrip() {
        let uri = super::device_uri("192.168.1.5", 52333, "HP LaserJet", "token+/=");
        let (host, port, printer, token) = parse_device_uri(&uri).unwrap();
        assert_eq!(host, "192.168.1.5");
        assert_eq!(port, 52333);
        assert_eq!(printer, "HP LaserJet");
        assert_eq!(token, "token+/=");
    }

    #[test]
    fn cloud_uri_roundtrip() {
        let uri = cloud_device_uri(
            "https://bridge.example.com:8443",
            "ABCD2345",
            "HP LaserJet",
            "token+/=",
            "a2V5+/=",
        );
        let (server, code, printer, token, key) = parse_cloud_device_uri(&uri).unwrap();
        assert_eq!(server, "https://bridge.example.com:8443");
        assert_eq!(code, "ABCD2345");
        assert_eq!(printer, "HP LaserJet");
        assert_eq!(token, "token+/=");
        assert_eq!(key, "a2V5+/=");
    }
}
