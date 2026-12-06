# Local TLS test fixtures

The DER certificates and `server-test-key.der` were generated specifically for
Lumi's loopback-only TLS tests on 2026-12-04. The private key is deliberately
public test material and has no role in production networking or user data.

An ECDSA P-256 test CA signs a localhost server certificate (DNS SAN `localhost`,
serverAuth usage, CA:FALSE) and a second certificate expired in January 2000.
The CA and normal server certificate expire in November 2046. The CA private
key is not distributed. OpenSSL was used only to create and independently inspect
these committed fixtures; tests execute Rust TLS code without OpenSSL/Python.

The tests temporarily trust only this root where explicitly stated. Production
HTTPS uses the normal WebPKI roots and never trusts this test CA. Tests cover a
trusted connection, unknown issuer, hostname mismatch, expiration, body byte
limits, and total download timeout. No external network or panel is used.
