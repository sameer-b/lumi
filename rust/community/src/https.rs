//! Native HTTPS using the supported rustls/Ring provider and verified roots.
//! Dependency scope is documented in `docs/RUST_TLS_QUALIFICATION.md`.
use crate::{Fetch, invalid};
use std::{
    io::{self, Read},
    sync::Arc,
    time::{Duration, Instant},
};
use url::Url;

// Ring remains a supported classical TLS provider. Its deprecation in rustls
// 0.23.48 signals missing post-quantum key exchange, not broken certificate
// verification. Keep this exception local to the explicitly chosen provider.
#[allow(deprecated)]
fn crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub struct Https {
    agent: ureq::Agent,
    timeout: Duration,
}
impl Default for Https {
    fn default() -> Self {
        Self::configured(ureq::tls::RootCerts::WebPki, Duration::from_secs(20), true)
    }
}
impl Https {
    fn configured(roots: ureq::tls::RootCerts, timeout: Duration, environment_proxy: bool) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(Arc::new(crypto_provider()))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .timeout_connect(Some(Duration::from_secs(10)));
        let config = if environment_proxy {
            config
        } else {
            config.proxy(None)
        };
        let agent = config.build().new_agent();
        Self { agent, timeout }
    }
}
impl Fetch for Https {
    fn fetch(&mut self, url: &str, limit: usize) -> io::Result<Vec<u8>> {
        let original = checked(url)?;
        let mut current = original.clone();
        let deadline = Instant::now() + self.timeout;
        for _ in 0..=10 {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|duration| !duration.is_zero())
                .ok_or_else(|| invalid("Catalog download exceeded its time limit."))?;
            let mut response = self
                .agent
                .get(current.as_str())
                .header("User-Agent", "Lumi-community-catalog")
                .header("Accept-Encoding", "identity")
                .config()
                .timeout_global(Some(remaining))
                .build()
                .call()
                .map_err(invalid)?;
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| invalid("Catalog redirect has no valid destination."))?;
                current = redirect(&original, &current, location)?;
                continue;
            }
            if !response.status().is_success() {
                return Err(invalid(format!(
                    "Catalog download failed (HTTP {}).",
                    response.status().as_u16()
                )));
            }
            if let Some(length) = response.headers().get("content-length") {
                let length: u64 = length.to_str().map_err(invalid)?.parse().map_err(invalid)?;
                if length > limit as u64 {
                    return Err(invalid("Catalog response exceeds its byte limit."));
                }
            }
            let mut bytes = Vec::new();
            response
                .body_mut()
                .as_reader()
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(invalid)?;
            if bytes.len() > limit {
                return Err(invalid("Catalog response exceeds its byte limit."));
            }
            if Instant::now() >= deadline {
                return Err(invalid("Catalog download exceeded its time limit."));
            }
            return Ok(bytes);
        }
        Err(invalid("Catalog exceeded its redirect limit."))
    }
}
fn checked(value: &str) -> io::Result<Url> {
    let url = Url::parse(value).map_err(invalid)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid(
            "Catalog requests require HTTPS without URL credentials.",
        ));
    }
    Ok(url)
}
fn redirect(original: &Url, current: &Url, location: &str) -> io::Result<Url> {
    let next = checked(current.join(location).map_err(invalid)?.as_str())?;
    if original.host_str() != next.host_str() {
        return Err(invalid(
            "Catalog redirects must stay on the original HTTPS host.",
        ));
    }
    Ok(next)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_cannot_downgrade_change_hosts_or_add_credentials() {
        let original = checked("https://raw.githubusercontent.com/sameer-b/lumi/path").unwrap();
        for location in [
            "http://raw.githubusercontent.com/file",
            "https://example.invalid/file",
            "https://user:pass@raw.githubusercontent.com/file",
            "//example.invalid/file",
        ] {
            assert!(redirect(&original, &original, location).is_err());
        }
        assert_eq!(
            redirect(&original, &original, "../safe").unwrap().as_str(),
            "https://raw.githubusercontent.com/sameer-b/safe"
        );
        assert!(Https::default().fetch("http://example.invalid", 1).is_err());
    }
}

#[cfg(test)]
mod loopback_tests {
    use super::*;
    use std::{io::Write, net::TcpListener, thread};
    const CERT: &[u8] = include_bytes!("../fixtures/server.der");
    const EXPIRED: &[u8] = include_bytes!("../fixtures/expired.der");
    const ROOT: &[u8] = include_bytes!("../fixtures/root.der");
    fn client(timeout: Duration) -> Https {
        Https::configured(
            ureq::tls::RootCerts::new_with_certs(&[ureq::tls::Certificate::from_der(ROOT)]),
            timeout,
            false,
        )
    }
    fn server(
        cert: &[u8],
        chunks: Vec<(Vec<u8>, Duration)>,
    ) -> (String, thread::JoinHandle<io::Result<()>>) {
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(
            include_bytes!("../fixtures/server-test-key.der").to_vec(),
        );
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(crypto_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![rustls::pki_types::CertificateDer::from(cert.to_vec())],
                key.into(),
            )
            .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            let socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => return Err(error),
                }
            };
            socket.set_read_timeout(Some(Duration::from_secs(1)))?;
            socket.set_write_timeout(Some(Duration::from_secs(1)))?;
            let connection =
                rustls::ServerConnection::new(Arc::new(config)).map_err(io::Error::other)?;
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let mut request = Vec::new();
            while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                if request.len() > 4096 {
                    return Err(io::Error::other("Oversized test request"));
                }
                let mut buffer = [0; 512];
                let count = stream.read(&mut buffer)?;
                if count == 0 {
                    return Ok(());
                }
                request.extend_from_slice(&buffer[..count]);
            }
            for (bytes, delay) in chunks {
                thread::sleep(delay);
                stream.write_all(&bytes)?;
                stream.flush()?;
            }
            Ok(())
        });
        (format!("https://localhost:{port}/"), worker)
    }
    fn response() -> Vec<(Vec<u8>, Duration)> {
        vec![(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
            Duration::ZERO,
        )]
    }
    #[test]
    fn trusted_tls_succeeds_and_unknown_issuer_wrong_name_and_expired_certificates_fail() {
        let (url, worker) = server(CERT, response());
        assert_eq!(
            client(Duration::from_secs(2)).fetch(&url, 16).unwrap(),
            b"ok"
        );
        worker.join().unwrap().unwrap();
        for (cert, wrong_name, untrusted, expected) in [
            (CERT, false, true, "unknownissuer"),
            (CERT, true, false, "name"),
            (EXPIRED, false, false, "expired"),
        ] {
            let (mut url, worker) = server(cert, response());
            if wrong_name {
                url = url.replace("localhost", "127.0.0.1");
            }
            let mut transport = if untrusted {
                Https::configured(ureq::tls::RootCerts::WebPki, Duration::from_secs(2), false)
            } else {
                client(Duration::from_secs(2))
            };
            let error = transport
                .fetch(&url, 16)
                .unwrap_err()
                .to_string()
                .to_lowercase();
            assert!(error.contains(expected), "Expected {expected}, got {error}");
            let _ = worker.join().unwrap();
        }
    }
    #[test]
    fn tls_body_length_and_stream_limits_are_enforced() {
        for bytes in [
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc".as_slice(),
            b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabc".as_slice(),
        ] {
            let (url, worker) = server(CERT, vec![(bytes.to_vec(), Duration::ZERO)]);
            assert!(
                client(Duration::from_secs(2))
                    .fetch(&url, 2)
                    .unwrap_err()
                    .to_string()
                    .contains("byte limit")
            );
            let _ = worker.join().unwrap();
        }
    }
    #[test]
    fn total_tls_deadline_expires_even_while_small_body_chunks_keep_arriving() {
        let mut chunks = vec![(
            b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\n".to_vec(),
            Duration::ZERO,
        )];
        chunks.extend((0..20).map(|_| (vec![b'a'], Duration::from_millis(20))));
        let (url, worker) = server(CERT, chunks);
        let error = client(Duration::from_millis(100))
            .fetch(&url, 32)
            .unwrap_err()
            .to_string()
            .to_lowercase();
        assert!(
            error.contains("timeout") || error.contains("time limit"),
            "{error}"
        );
        let _ = worker.join().unwrap();
    }
}
