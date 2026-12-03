//! S3 phone gateway HTTP binding.
//! Host: unavailable. Target (`esp-idf`): Wi-Fi SoftAP + EspHttpServer `/api/v1/*`.
//! Protected routes require `Authorization: Bearer <token>`.

use crate::gateway::GatewayState;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GatewayHttpError {
    #[error("wifi: {0}")]
    Wifi(String),
    #[error("http: {0}")]
    Http(String),
    #[error("unavailable on host builds")]
    Unavailable,
}

/// Parse `Authorization: Bearer <token>` — returns None if missing/malformed.
pub fn parse_bearer(header: Option<&str>) -> Option<&str> {
    let h = header?.trim();
    let rest = h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer "))?;
    let token = rest.trim();
    if token.is_empty() || token.len() > 256 {
        return None;
    }
    Some(token)
}

#[cfg(not(feature = "esp-idf"))]
pub struct GatewayHttpServer;

#[cfg(not(feature = "esp-idf"))]
impl GatewayHttpServer {
    pub fn start(_state: GatewayState) -> Result<Self, GatewayHttpError> {
        Err(GatewayHttpError::Unavailable)
    }
}

#[cfg(feature = "esp-idf")]
mod target {
    use super::*;
    use crate::gateway::{GatewayApi, GatewayError};
    use esp_idf_svc::eventloop::EspSystemEventLoop;
    use esp_idf_svc::hal::prelude::Peripherals;
    use esp_idf_svc::http::server::{Configuration, EspHttpServer, Request};
    use esp_idf_svc::io::{Read, Write};
    use esp_idf_svc::nvs::EspDefaultNvsPartition;
    use esp_idf_svc::wifi::{
        AccessPointConfiguration, BlockingWifi, Configuration as WifiConfig, EspWifi,
    };
    use std::sync::{Arc, Mutex};

    const MAX_BODY: usize = 512;

    pub struct GatewayHttpServer {
        _wifi: BlockingWifi<EspWifi<'static>>,
        _server: EspHttpServer<'static>,
        state: Arc<Mutex<GatewayState>>,
    }

    impl GatewayHttpServer {
        pub fn start(state: GatewayState) -> Result<Self, GatewayHttpError> {
            let peripherals = Peripherals::take()
                .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;
            let sys = EspSystemEventLoop::take()
                .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;
            let nvs = EspDefaultNvsPartition::take()
                .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;

            let mut wifi = BlockingWifi::wrap(
                EspWifi::new(peripherals.modem, sys.clone(), Some(nvs))
                    .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?,
                sys,
            )
            .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;

            let ap_pass = option_env!("DRAGONTRACE_AP_PASSWORD").ok_or_else(|| {
                GatewayHttpError::Wifi(
                    "DRAGONTRACE_AP_PASSWORD must be set at build time (>= 8 chars)".into(),
                )
            })?;
            if ap_pass.len() < 8 {
                return Err(GatewayHttpError::Wifi(
                    "DRAGONTRACE_AP_PASSWORD must be >= 8 characters".into(),
                ));
            }
            wifi.set_configuration(&WifiConfig::AccessPoint(AccessPointConfiguration {
                ssid: "DragonTrace-GW".try_into().unwrap_or_default(),
                password: ap_pass.try_into().unwrap_or_default(),
                auth_method: esp_idf_svc::wifi::AuthMethod::WPA2Personal,
                ..Default::default()
            }))
            .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;
            wifi.start()
                .map_err(|e| GatewayHttpError::Wifi(format!("{e:?}")))?;

            let shared = Arc::new(Mutex::new(state));
            let mut server = EspHttpServer::new(&Configuration::default())
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;

            register_routes(&mut server, shared.clone())?;

            Ok(Self {
                _wifi: wifi,
                _server: server,
                state: shared,
            })
        }

        pub fn state(&self) -> Arc<Mutex<GatewayState>> {
            self.state.clone()
        }
    }

    fn auth_from_req(
        req: &Request<&mut esp_idf_svc::http::server::EspHttpConnection>,
        st: &Arc<Mutex<GatewayState>>,
    ) -> Result<(), GatewayError> {
        let header = req.header("Authorization");
        let token = super::parse_bearer(header).ok_or(GatewayError::Unauthorized)?;
        let mut g = st.lock().unwrap();
        GatewayApi::require_auth(&mut g, Some(token), chrono::Utc::now())
    }

    fn map_auth_err(e: GatewayError) -> (u16, &'static [u8]) {
        match e {
            GatewayError::Unauthorized | GatewayError::NotPaired | GatewayError::PairingExpired => {
                (401, br#"{"error":"unauthorized"}"#)
            }
            GatewayError::RateLimited => (429, br#"{"error":"rate_limited"}"#),
            GatewayError::Unavailable => (503, br#"{"error":"unavailable"}"#),
            _ => (400, br#"{"error":"bad_request"}"#),
        }
    }

    fn register_routes(
        server: &mut EspHttpServer<'static>,
        shared: Arc<Mutex<GatewayState>>,
    ) -> Result<(), GatewayHttpError> {
        {
            let st = shared.clone();
            server
                .fn_handler("/api/v1/status", esp_idf_svc::http::Method::Get, move |req| {
                    let body = {
                        let g = st.lock().unwrap();
                        serde_json::to_vec(&GatewayApi::status(&g)).unwrap_or_default()
                    };
                    let mut resp = req.into_ok_response()?;
                    resp.write_all(&body)?;
                    Ok(())
                })
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;
        }
        {
            let st = shared.clone();
            server
                .fn_handler("/api/v1/metrics", esp_idf_svc::http::Method::Get, move |req| {
                    if let Err(e) = auth_from_req(&req, &st) {
                        let (code, body) = map_auth_err(e);
                        let mut resp = req.into_status_response(code)?;
                        resp.write_all(body)?;
                        return Ok(());
                    }
                    let result = {
                        let g = st.lock().unwrap();
                        GatewayApi::metrics(&g)
                    };
                    match result {
                        Ok(m) => {
                            let body = serde_json::to_vec(&m).unwrap_or_default();
                            let mut resp = req.into_ok_response()?;
                            resp.write_all(&body)?;
                        }
                        Err(e) => {
                            let (code, body) = map_auth_err(e);
                            let mut resp = req.into_status_response(code)?;
                            resp.write_all(body)?;
                        }
                    }
                    Ok(())
                })
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;
        }
        {
            let st = shared.clone();
            server
                .fn_handler("/api/v1/nodes", esp_idf_svc::http::Method::Get, move |req| {
                    if let Err(e) = auth_from_req(&req, &st) {
                        let (code, body) = map_auth_err(e);
                        let mut resp = req.into_status_response(code)?;
                        resp.write_all(body)?;
                        return Ok(());
                    }
                    let (status, body) = {
                        let g = st.lock().unwrap();
                        match GatewayApi::nodes(&g) {
                            Ok(n) => (200u16, serde_json::to_vec(&n).unwrap_or_default()),
                            Err(e) => {
                                let (c, b) = map_auth_err(e);
                                (c, b.to_vec())
                            }
                        }
                    };
                    let mut resp = req.into_status_response(status)?;
                    resp.write_all(&body)?;
                    Ok(())
                })
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;
        }
        {
            let st = shared.clone();
            server
                .fn_handler(
                    "/api/v1/pair/begin",
                    esp_idf_svc::http::Method::Post,
                    move |req| {
                        let _code = {
                            let mut g = st.lock().unwrap();
                            g.begin_pairing(chrono::Utc::now())
                        };
                        eprintln!("dragontrace pairing code available on serial console only");
                        let mut resp = req.into_ok_response()?;
                        resp.write_all(br#"{"ok":true}"#)?;
                        Ok(())
                    },
                )
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;
        }
        {
            let st = shared.clone();
            server
                .fn_handler(
                    "/api/v1/pair/complete",
                    esp_idf_svc::http::Method::Post,
                    move |mut req| {
                        let mut buf = [0u8; MAX_BODY];
                        let n = req.read(&mut buf).unwrap_or(0);
                        if n >= MAX_BODY {
                            let mut resp = req.into_status_response(400)?;
                            resp.write_all(br#"{"error":"body_too_large"}"#)?;
                            return Ok(());
                        }
                        #[derive(serde::Deserialize)]
                        struct Body {
                            code: String,
                        }
                        let parsed: Result<Body, _> = serde_json::from_slice(&buf[..n]);
                        let mut g = st.lock().unwrap();
                        match parsed {
                            Ok(p) if p.code.len() <= 16 => {
                                match g.complete_pairing(&p.code, chrono::Utc::now()) {
                                    Ok(token) => {
                                        let resp_body =
                                            serde_json::json!({ "token": token }).to_string();
                                        let mut resp = req.into_ok_response()?;
                                        resp.write_all(resp_body.as_bytes())?;
                                    }
                                    Err(e) => {
                                        let (code, body) = map_auth_err(e);
                                        let mut resp = req.into_status_response(code)?;
                                        resp.write_all(body)?;
                                    }
                                }
                            }
                            Ok(_) => {
                                let mut resp = req.into_status_response(400)?;
                                resp.write_all(br#"{"error":"invalid_code"}"#)?;
                            }
                            Err(_) => {
                                let mut resp = req.into_status_response(400)?;
                                resp.write_all(br#"{"error":"bad_json"}"#)?;
                            }
                        }
                        Ok(())
                    },
                )
                .map_err(|e| GatewayHttpError::Http(format!("{e:?}")))?;
        }
        Ok(())
    }
}

#[cfg(feature = "esp-idf")]
pub use target::GatewayHttpServer;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{GatewayApi, GatewayError, GatewayState};
    use chrono::Utc;

    #[test]
    fn parse_bearer_valid() {
        assert_eq!(parse_bearer(Some("Bearer abc.def")), Some("abc.def"));
        assert_eq!(parse_bearer(Some("bearer tok")), Some("tok"));
    }

    #[test]
    fn parse_bearer_rejects_missing_malformed() {
        assert!(parse_bearer(None).is_none());
        assert!(parse_bearer(Some("")).is_none());
        assert!(parse_bearer(Some("Basic x")).is_none());
        assert!(parse_bearer(Some("Bearer ")).is_none());
        assert!(parse_bearer(Some(&format!("Bearer {}", "x".repeat(300)))).is_none());
    }

    #[test]
    fn require_auth_missing_token() {
        let mut g = GatewayState::new("0.1.0");
        assert!(matches!(
            GatewayApi::require_auth(&mut g, None, Utc::now()),
            Err(GatewayError::Unauthorized)
        ));
    }

    #[test]
    fn require_auth_valid_session() {
        let mut g = GatewayState::new("0.1.0");
        let now = Utc::now();
        let code = g.begin_pairing(now);
        let token = g.complete_pairing(&code, now).unwrap();
        assert!(GatewayApi::require_auth(&mut g, Some(&token), now).is_ok());
        assert!(matches!(
            GatewayApi::require_auth(&mut g, Some("deadbeef"), now),
            Err(GatewayError::Unauthorized)
        ));
    }
}
