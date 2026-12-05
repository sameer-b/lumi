# Native community HTTPS qualification

Community catalog validation, pinned revisions, offline caching, bundle
verification, and explicit import are native Rust. Tests use an injected fetcher
and committed public bundles; they never access the network or a panel.

The `lumi-community/network` feature is a qualification prototype and is disabled
by default. It uses pinned ureq 3.5.2, rustls, and rustls-rustcrypto 0.1.0-pre.0.
ureq's default native crypto provider is disabled. `cargo tree -p lumi-community
--all-features -i ring` reports no enabled dependency path to ring. No OpenSSL,
native TLS, C crypto provider, curl subprocess, Python helper, or disabled
certificate verification is used by this transport.

The RustCrypto provider's [upstream README](https://github.com/RustCrypto/rustls-rustcrypto)
explicitly warns against production use. The current branch must not be promoted
as a qualified replacement on the strength of an HTTPS smoke check. This is an
open release gate for the strict Rust-only port, alongside the codec gates.

Transport behavior under test:

- HTTPS and certificate/hostname verification are required.
- Redirects remain on the original HTTPS host; URL credentials are rejected.
- Requests send the existing catalog User-Agent and identity encoding.
- Downloads have a 20-second total deadline, a 10-second connection timeout,
  a redirect bound, and content-length/streamed-byte limits.
- An explicit refresh pins the index and bundles to one complete commit SHA.
- Startup does not fetch a catalog or start networking automatically.

Offline regression checks cover unsafe metadata, revision pinning, checksum
failure, untrusted cache symlinks, metadata/bundle mismatch, cache pruning, and
preview preflight without installation. Loopback tests now verify a trusted TLS
connection and rejection of unknown issuers, wrong hostnames, and expired
certificates. They also check body byte bounds and a total timeout while small
body chunks keep arriving. An isolated GitHub refresh succeeded on 2026-12-04,
pinning revision `579a052da4814e728566320d84641b21d63fe6b4`.

Before enabling networking by default, finish dependency/security review and
resolve the upstream provider's production warning. The recorded tests do not
supersede that warning. An isolated read-only smoke check
can be run with:

```sh
cargo run -p lumi-community --features network --example qualify_refresh -- /tmp/lumi-native-community-cache
```

## Alternative provider review (2026-12-05)

Graviola/rustls-graviola 0.4.6 was reviewed as an alternative, not added to the
dependency graph. The provider wrapper declares Rust 1.85, but its graviola
dependency requires 1.89, above Lumi's 1.88 minimum. The
[upstream status and limitations](https://github.com/ctz/graviola) also retain a
new-project caution and require AVX2/ADX/BMI2 and other CPU features on x86_64;
these cannot silently become minimum requirements for all Arch installations.
It incorporates formally verified assembly, so it would also require an
explicit interpretation of the strict Rust-only dependency gate. This review
does not resolve the current provider's production warning or justify enabling
the existing network prototype by default.
