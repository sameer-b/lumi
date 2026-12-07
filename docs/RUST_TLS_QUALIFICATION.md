# Native community HTTPS qualification

Community catalog validation, pinned revisions, offline caching, bundle
verification, and explicit import are native Rust. Default desktop builds now
include HTTPS; headless builds can omit it. Only an explicit catalog refresh
starts a download. Startup and bundled catalog browsing remain offline.

The transport uses pinned ureq 3.5.2 and rustls 0.23.48 with its explicit Ring
provider and WebPKI roots. The experimental rustls-rustcrypto provider was
removed: its upstream production warning made it unsuitable for release.
No Python helper, curl subprocess, OpenSSL, or disabled certificate verification
is used.

The accepted `RUST_PORT_PLAN.md` defines Rust scope as Lumi-owned code and
explicitly permits third-party libraries. Ring contains C/assembly internals;
this is a declared third-party dependency, not a claim that every dependency
is implemented in Rust. The stricter media conversion gate remains unchanged.
Rustls 0.23.48 deprecates its Ring provider because it lacks post-quantum
algorithms. A narrowly scoped lint allowance records that limitation; certificate
and hostname checks remain enabled. Ring supplies conventional TLS key exchange.
Upstream provider guidance: <https://github.com/rustls/rustls>.

Transport behavior under test:

- HTTPS and certificate/hostname verification are required.
- Redirects remain on the original HTTPS host; URL credentials are rejected.
- Requests send the existing catalog User-Agent and identity encoding.
- Downloads have a 20-second total deadline, a 10-second connection timeout,
  a redirect bound, and content-length/streamed-byte limits.
- An explicit refresh pins the index and bundles to one complete commit SHA.

Offline regressions cover unsafe metadata, revision pinning, checksum failure,
untrusted cache symlinks, metadata/bundle mismatch, cache pruning, and preview
preflight without installation. Ten community tests passed with the supported
provider, including trusted loopback TLS, rejection of unknown issuers, wrong
hostnames and expired certificates, byte bounds, and a total timeout despite
continuously arriving small chunks. An isolated GitHub refresh succeeded on
2026-12-05, pinning revision
`579a052da4814e728566320d84641b21d63fe6b4`. It did not import Faces, modify the
user's settings, or contact the panel. Cargo audit reported zero known
vulnerabilities; six unmaintained-dependency warnings remain elsewhere in the
graph. Neither result is a guarantee against undiscovered defects.

An isolated read-only refresh can be repeated with a new output directory:

```sh
cargo run -p lumi-community --features network --example qualify_refresh -- /tmp/lumi-native-community-cache
```

## Alternative provider review (2026-12-05)

Graviola/rustls-graviola 0.4.6 was reviewed, not added. The wrapper declares Rust
1.85, but its graviola dependency requires 1.89, above Lumi's 1.88 minimum.
Its upstream status also retains a new-project caution and requires AVX2/ADX/BMI2
and other x86_64 CPU features. These cannot silently become requirements for all
Arch installations. See <https://github.com/ctz/graviola>.

Historical alpha3 package qualification predates this provider change and keeps
networking disabled by default. A newer source checkout must not be confused
with that previously built artifact.
