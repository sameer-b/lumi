# Contribute a Face

Community Faces are curated in this repository and reviewed through pull
requests. Downloads contain declarative layouts and optional static image/font
assets; they cannot execute scripts. A catalog checksum establishes consistency
with the pinned repository revision, not independent trust in its maintainers.

1. Create or customize a Face through **Faces → Edit face…**. Save a copy with a
   distinct lowercase ID; advanced authors can edit the exported manifest.
2. Use **Export selected face…** and choose `.lumiface`. Choose a descriptive
   ID/name, credit the original author, and keep a redistributable license.
   Every bundled asset must carry author/license/notice metadata. Do not include
   private content, proprietary fonts without redistribution rights, or scripts.
3. Add the bundle to `community/faces/ID.lumiface`. Bundles in this catalog are
   limited to 8 MiB, 16 assets, and the normal rendering/mask limits.
4. On the Rust port branch, run `cargo run --locked -p lumi-build-tools -- catalog`.
   This validates bundles and normal/extreme rendering budgets offline, then
   atomically replaces the index. Run the same command with `--check` and
   `cargo test --workspace --all-features --locked` before submitting.
   The stable Python source still supports `python tools/build_catalog.py`. This validates
   the bundle, native assets and rendered mask budget, and regenerates
   `community/catalog.json`. Run `python tools/build_catalog.py --check` and
   `python -m pytest -q` before submitting.
5. Open a PR with a preview/screenshot, author/license information, and any
   physical panel testing. CI checks the exact bundle hashes and rendering.
   Maintainers can merge qualifying contributions without waiting on the
   original upstream author.

Changing a published Face to different content with the same imported ID will
not overwrite users' local copies. Use a new versioned ID when sharing a
replacement that should coexist. Users keep local styling and saved snapshots.

The browser is opt-in. Refresh resolves this fork's master to a commit SHA,
then fetches the index and bundles at that immutable revision. Paths cannot
select arbitrary servers/files. Downloads use HTTPS, bounded reads and timeouts,
and verified SHA-256/size metadata. A normal import still validates every bundle.
The browser regenerates previews; packaged preview images are never trusted as
rendering instructions. Selecting a preview does not install or apply it.

The last validated index is available offline. Verified downloads use a separate
LRU disk cache at `~/.cache/lumi/community/v1/`, limited to 16 bundles and 64 MiB;
the index is at most 256 KiB. Delete this directory to clear catalog downloads.
Imported Faces and permanent assets remain in the local library and do not need
the network. An offline cache cannot promise that an unfetched Face is available.
