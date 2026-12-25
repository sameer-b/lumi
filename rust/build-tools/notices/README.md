# Pinned upstream notices

Some crate archives omit the workspace-level software licenses. These copies
come from the precise repository commits in each crate's `.cargo_vcs_info.json`.
`manifest.json` records the matching crate versions, SPDX expressions, repository
commits, original URLs, and SHA-256 hashes. The native release tool verifies those
identities and hashes before including the text in a package's notices.

These are upstream license notices, not new Lumi application code. Retain their
original copyright and license text. For a dependency update, inspect the new
crate and upstream revision, update the mapping/copies, and rerun the tool tests.
The generator refuses unknown missing notices instead of inventing attribution.
It also collects font notices from the published GUI font crate.
