//! S3 phone gateway HTTP binding.
//! Host: unavailable. Target (`esp-idf`): Wi-Fi SoftAP + EspHttpServer `/api/v1/*`.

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
    use esp_idf_svc::http::server::{Configuration, EspHttpServer};
    use esp_idf_svc::io::{Read, Write};
    use esp_idf_svc::nvs::EspDefaultNvsPartition;
    use esp_idf_svc::wifi::{
        AccessPointConfiguration, BlockingWifi, Configuration as WifiConfig, EspWifi,
    };
    use std::sync::{Arc, Mutex};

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

            // SoftAP password must be provisioned at build time. No open production AP.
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
                        Err(GatewayError::Unavailable) => {
                            let mut resp = req.into_status_response(503)?;
                            resp.write_all(b"{\"error\":\"unavailable\"}")?;
                        }
                        Err(GatewayError::Unauthorized) => {
                            let mut resp = req.into_status_response(401)?;
                            resp.write_all(b"{\"error\":\"unauthorized\"}")?;
                        }
                        Err(_) => {
                            let mut resp = req.into_status_response(400)?;
                            resp.write_all(b"{\"error\":\"bad_request\"}")?;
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
                    let (status, body) = {
                        let g = st.lock().unwrap();
                        match GatewayApi::nodes(&g) {
                            Ok(n) => (200u16, serde_json::to_vec(&n).unwrap_or_default()),
                            Err(_) => (401, b"{\"error\":\"unauthorized\"}".to_vec()),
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
                        let code = {
                            let mut g = st.lock().unwrap();
                            g.begin_pairing(chrono::Utc::now())
                        };
                        // Serial console only — never HTTP body or general log sinks.
                        eprintln!("dragontrace pairing code (serial only): {code}");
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
                        let mut buf = [0u8; 256];
                        let n = req.read(&mut buf).unwrap_or(0);
                        #[derive(serde::Deserialize)]
                        struct Body {
                            code: String,
                        }
                        let parsed: Result<Body, _> = serde_json::from_slice(&buf[..n]);
                        let mut g = st.lock().unwrap();
                        match parsed {
                            Ok(p) => match g.complete_pairing(&p.code, chrono::Utc::now()) {
                                Ok(token) => {
                                    let resp_body =
                                        serde_json::json!({ "token": token }).to_string();
                                    let mut resp = req.into_ok_response()?;
                                    resp.write_all(resp_body.as_bytes())?;
                                }
                                Err(_) => {
                                    let mut resp = req.into_status_response(401)?;
                                    resp.write_all(b"{\"error\":\"pairing_failed\"}")?;
                                }
                            },
                            Err(_) => {
                                let mut resp = req.into_status_response(400)?;
                                resp.write_all(b"{\"error\":\"bad_json\"}")?;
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
