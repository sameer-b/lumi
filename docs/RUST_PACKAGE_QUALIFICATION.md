# Native Arch package qualification

The separate `packaging/arch/PKGBUILD.rust` builds the Rust rewrite as a
qualification candidate. It does not replace the stable recipe yet and has not
been accepted into an official Arch repository. No native candidate has been installed on the host. Some chroot checks install
into the disposable build copy; the host Lumi service, launcher, USB policy and
panel remain untouched.

Evidence scope clarification: older entries describing "offline staging/rollback
verification" refer to executable staging and prior-target checksum verification.
They do not prove selection rollback or a live-owner upgrade. Alpha 12 below
adds an explicit offline install/upgrade/selection-rollback/uninstall test with
system operations stubbed. Live native lifecycle qualification remains open.

## Recorded build

- Source: `2b1fe314dc13e51b5120fd9d62f2e3bdadc3d431`, downloaded from the fork's
  commit-pinned codeload archive and verified against the recipe checksum.
- Command: `makepkg --nodeps --noconfirm`, in a new temporary build directory,
  with an existing Cargo cache/target directory. Dependencies were already
  available; this is not yet a clean-chroot or clean-OS qualification.
- Native default desktop executable and offline notice collector built with the
  lockfile. All 264 workspace tests passed (one separately exercised release
  staging test is normally ignored). Desktop entry validation and empty-profile
  native diagnostics passed. Community TLS qualification is not enabled in the
  release binary; the offline examples remain available.
- Package: `lumi-rust-0.3.0alpha1.g2b1fe31-1-x86_64.pkg.tar.zst`, 9,071,093 bytes.
  SHA-256: `8186854f5acf3fa843c6b984d7126b101f1faacb7f384928d61a253908236ebc`.
- Payload: native executable, embedded resources, systemd unit/USB policy,
  desktop entry, documentation, bundled-font licenses, and 295 component notice
  files plus their manifest. Inspection found no `.py`, `.pyc`, `.pyo`, venv,
  or `site-packages` payload.
- The extracted executable passed help, fonts, Face listing, and desktop/system
  diagnostics with `PATH` pointing to a nonexistent directory, a temporary HOME,
  and a working directory outside the checkout. No serial device was opened.

## Alpha 2 refresh

- Source: `e8a164d099552302823bdff966c2c4f2f7ac9541`, checksum-pinned
  codeload archive, built in a fresh temporary directory with the existing
  Cargo cache/target. This remains a host build, not a clean-chroot check.
- `makepkg --nodeps --noconfirm` passed, including all 295 workspace tests,
  desktop entry validation and empty-profile diagnostics. The build includes
  bounded Matroska AVC, animated media previews, native file pickers and the
  patched ZIP dependency. Later GIF disposal fixes are not in this package.
- Package: `lumi-rust-0.3.0alpha2.ge8a164d-1-x86_64.pkg.tar.zst`,
  9,387,397 bytes, SHA-256
  `27278be34528ca81d22f5efd741ee1f1f1162c18913a3bf62e1a4edeaa7bcbf9`.
- Extracted payload: no Python source/bytecode, venv or site-packages;
  298 dependency notice/manifest files. Help and desktop/system diagnostics
  passed with a new HOME and a nonexistent PATH, without opening the panel.
- The new chooser dynamically loads system D-Bus and uses the desktop portal.
  Both runtime dependencies are declared; desktop-specific portal backend
  guidance is included. Host namcap still reports the previously documented
  stale Ubuntu-font-1.0 SPDX error and dynamic-library/tool warnings. This
  refresh did not re-run the current-SPDX namespace workaround.
- No package was installed; the stable application remains the production owner.

## Alpha 3 refresh

- Source: `24a4de22ffa9c005c1113a2cea7d9ace9792d4d6`, pinned archive with
  verified checksum. A fresh host build passed all 317 workspace tests,
  desktop entry validation and empty-profile diagnostics. This includes
  corrected renderer compositing/corners, bounded GIF disposal/color handling,
  VP8 IVF/WebM/Matroska, and the shared CFR selector.
- Package: `lumi-rust-0.3.0alpha3.g24a4de2-1-x86_64.pkg.tar.zst`,
  9,493,163 bytes, SHA-256
  `c87074c17e444ec5bef31e2f62ac53896c2c20dd84cb89ecb5d4c0c9a6408279`.
- Extracted payload has no Python source/bytecode, venv or site-packages;
  299 dependency notice/manifest files include the VP8 decoder's BSD notice.
  Help and desktop/system diagnostics pass with a new HOME and nonexistent
  PATH. The package was not installed and opened no serial device.
- Clean-chroot/install/upgrade and physical qualification remain open. The
  previously recorded host namcap/SPDX-data limitation was not requalified in
  this refresh. Community HTTPS is still default-off in this pinned candidate.

## Alpha 4 refresh and clean Arch build

- Source: `4fe07cb2d8c6ad7c1aabbd3406d5e2d1d008301f`, archive SHA-256
  `621312749c6580c19b1b3d9cd7c16246528d7f897348295ce7891afa41d07b14`.
  This includes default explicit-refresh HTTPS, exact native fonts, bounded
  rendering caches and shared image sampling/cache revision 4.
- Both the host build and a new devtools `extra-x86_64-build` chroot passed all
  331 Rust tests, exact equality for 34 reference RGBA/mask frames and 8,160
  font/unit/clock/metric pixel/payload cases, desktop validation and isolated
  diagnostics. The chroot used only official core/extra repositories, baseline
  x86_64 flags, Rust 1.100.1, GCC 16.2.1, FreeType 2.15.0 and HarfBuzz 15.2.0.
- Preferred clean-chroot artifact:
  `lumi-rust-0.3.0alpha4.g4fe07cb-1-x86_64.pkg.tar.zst`, 9,094,578 bytes,
  SHA-256 `cde3eb00732ecabf6e87cf368c0677bf429b032ddb4db4a21d2664b93e13d8b4`.
  The host artifact is 10,488,402 bytes, SHA-256
  `c24f68607f879ddb6c3c08620a444ecf2c71ed210b0e2a5ad5f2fa8a064224d4`.
  Different host build settings produced different artifacts; this is not a
  byte-reproducibility claim.
- The package was installed only inside the build chroot for namcap. Extracted
  clean-chroot help and no-device desktop/system diagnostics passed with a new
  HOME and nonexistent PATH. No Python source/bytecode, venv or site-packages
  appear in the payload. Its 318 dependency notice/manifest files include the
  shared sampler attribution; no development RPATH/RUNPATH is present.
- Clean-chroot namcap still reports the valid Ubuntu-font-1.0 identifier as
  unknown because its identifier data is stale. A read-only private mount
  namespace using official SPDX 3.27.0 identifiers removes that error; only
  the expected dynamic-library/tool warnings remain. Neither host nor chroot
  license data was changed. checkpkg has no repository version to compare
  because lumi-rust is not an official repository package.
- No package was installed on the host and no serial device was opened. Host
  production activation, upgrade/migration and physical-panel qualification
  remain open. The frozen panel has not been represented as recovered.

## Host checker findings

Static ELF scanning reports dynamically loaded display libraries and invoked
systemd tools as potentially unused. They remain runtime dependencies. `libgcc`
was selected using the actual installed owner of `libgcc_s.so.1`.

The host `licenses` database is version `20240728`; it lacks
`Ubuntu-font-1.0`, which is a valid identifier in the
[official SPDX list](https://spdx.org/licenses/Ubuntu-font-1.0.html). An isolated
read-only namespace with current official SPDX identifiers removes this stale
checker-data error. The host license database was not changed. Namcap still
reports the expected dynamic-library/tool and ELF-loader warnings; no unresolved
error remains with current SPDX data. Full notice text, including GUI font
licenses, is preserved in the package.

## Remaining release gates

Full feature/visual/media parity, broader codecs, physical panel playback and
recovery, installer OS activation and migration, clean-chroot/package install and
upgrade/rollback, final Python source removal, and release signing remain open.
The native package result proves an interpreter-free artifact can be built and
inspected; it does not justify production cutover yet.

## Alpha 5 clean-chroot refresh (2026-12-05)

- Source `5a9b8867ea683285d36a79141927617d70bebd03`; commit-pinned codeload
  archive SHA-256
  `ce2f391614240d113f461e5d428e1a3b04571e29c2dbfa85ce99cfc9808d19c6`.
  The source includes all six synthetic HEVC MP4 fixtures despite the broad
  media ignore rule. A separate clean exported checkout passed all 356 tests.
- `extra-x86_64-build` used the existing clean official core/extra Arch chroot,
  synchronized before building. The build passed all 356 workspace tests,
  the 34-frame exact RGBA/mask gate, all 8,160 exact pixel/payload variants,
  desktop entry validation and empty-profile diagnostics. The optimized package
  includes the integrated text/image/drawing changes, VP9 and HEVC Main input,
  corrected thumbnail scaling and conversion cache revision 5.
- Artifact: `lumi-rust-0.3.0alpha5.g5a9b886-1-x86_64.pkg.tar.zst`, 9,414,732
  bytes, SHA-256
  `35fc56a797a06f4013c0722d12b0f0d35b4d4141cdb3a4372c3b848371f00fda`.
  BuildInfo records FreeType 2.15.0-1, HarfBuzz 15.2.0-1, Rust 1:1.100.1-1
  and GCC/libgcc 16.2.1+r23+gd564253eb6c8-1. This is a qualification build,
  not a claim of independently reproduced package bytes.
- The extracted payload contains no Python source/bytecode, venv or
  site-packages. All 320 dependency notices plus their manifest are included,
  with pinned supplemental HEVC permission text. Help, fonts, Face listing and
  desktop/system-only diagnostics ran from a new profile with PATH pointing to
  a nonexistent directory. The separately enabled optimized-release staging
  test also passed using the extracted package binary, without activating a
  service. The executable has no RPATH/RUNPATH; direct library
  dependencies are the system font engines, libgcc, libm, libc and loader.
- The clean-chroot namcap result retains the known outdated SPDX-list error
  for valid `Ubuntu-font-1.0`, plus loader/dlopen/tool dependency warnings.
  A second read-only check in a private user/mount namespace bound the official
  SPDX 3.27.0 identifier list (699 entries) only inside that namespace: no error
  messages remained. The host identifier file was unchanged. Existing dynamic
  dependency warnings remain; required runtime dependencies were retained.
- checkpkg has no official-repository `lumi-rust` package to compare and skips
  that comparison. This does not establish official repository acceptance.
  The candidate was installed only inside the build chroot for its checks;
  the host still runs the stable `lumi 0.2.0rc20-1` package. No production
  launcher/service/USB policy, user settings or physical panel operation changed.

## Alpha6: fixed-point media and ten-bit preparation (2026-12-06)

- Source: `deb3239bea6abbe431a915c6a017af8553569db8`, pinned in the separate
  native recipe. Full-commit codeload SHA-256:
  `d9c52faa9dd138cf8f3525b2be37ab7f78f1cb68da8b3aa6786774c9ca1b4779`.
  NATIVE-INSTALL.md SHA-256 remains
  `65ed14b301f8866ff68ee63428f1bfe181485b93be1325e0bb227489e96e0fb8`.
- Command: `sudo extra-x86_64-build -r /var/lib/lumi-arch-qualification-20261205`,
  from `/home/sam/dev/lumi-arch-alpha6.NMRvo2`. The official core/extra master
  was synchronized and a clean disposable user copy built/check-tested it.
  This includes the AV1, fixed-point scaler, HEVC Main10, AV1 ten-bit and
  reordered-VFR duration corrections; it is not the older alpha5 source.
- Build/check succeeded: all 377 workspace tests, 34 exact default RGBA/mask
  comparisons and 8,160 exact font/unit/clock/metric pixel/wire comparisons.
  Empty-profile diagnostics and desktop-file validation passed. The normally
  ignored optimized-release staging test was separately run against the
  extracted package executable and passed without launching an owner.
- Package: `lumi-rust-0.3.0alpha6.gdeb3239-1-x86_64.pkg.tar.zst`, 9,978,237 bytes.
  SHA-256: `c0b08934c427b1cfb3b042af09ffaee36dfb76a9d8eaf44927838fb72f72ae90`.
  The artifact remains in the build directory above.
- BUILDINFO records Rust 1:1.100.1-1, FreeType 2.15.0-1, HarfBuzz 15.2.0-1,
  GCC/libgcc 16.2.1+r23+gd564253eb6c8-1. This is not a reproducible-byte claim.
- Payload inspection found no .py/.pyc/.pyo, venv or site-packages entries.
  It includes 334 dependency notice files plus their manifest. ELF NEEDED
  entries are HarfBuzz, FreeType, libgcc_s, libm, libc and the dynamic loader;
  no RPATH/RUNPATH or FFmpeg linkage was found. Generated GL binding panic
  locations retain three /build paths, producing makepkg's srcdir warning;
  these are source locations, not runtime resource or loader paths.
- The extracted executable passes help, fonts, `face list` and read-only
  system/desktop diagnostics with a new private HOME/XDG profile and
  PATH=/nonexistent. No production profile/socket was used. The staged-release
  test also verifies offline operation without a Python runtime.
- Namcap's installed old SPDX identifier data still rejects Ubuntu-font-1.0.
  Checking in a private user/mount namespace with the pinned official SPDX
  3.27.0 identifier list produces no E records; the host list is unchanged.
  Dynamic-loader/dlopen dependency warnings remain, as do the duplicated
  font-library make-dependency warnings. checkpkg is skipped because there is
  no official repository lumi-rust package to compare.
- The host remains on lumi 0.2.0rc20-1. No native package install, service
  handoff, USB-policy change or media/settings change was performed. The
  existing owner now reports ready after a later host reboot; visible updates
  remain unverified and the new read-only soak is still running.

Durable local evidence is under `/home/sam/dev/lumi-qualification-20261206/`:
alpha6-clean-build.log, alpha6-buildinfo.txt, alpha6-payload.txt,
alpha6-elf-dynamic.txt, alpha6-pinned-spdx-namcap.log, alpha6-doctor.log,
alpha6-fonts.log, alpha6-faces.log and alpha6-staging-test.log. This qualifies
this build/extracted runtime; it does not complete installation/OS migration,
full media/color/desktop parity, official repository acceptance or physical
playback. All Python reference sources still need removal before the final PR.

## Alpha7: shared JPEG and AVI containers (2026-12-07 UTC)

- Pinned source `4ddd8ddf2bcff4fedd28fdcbd79f817d37d5bdff`; full codeload
  archive SHA-256 `6256fbd61b87d395219df9e8f6aba9c9b9e8fa92b1afcadf36dc8e749552a100`.
  NATIVE-INSTALL.md checksum remains unchanged. Includes shared pure-Rust JPEG
  decode/encode and bounded AVI VP8/VP9/AV1 support, cache revision 8.
- Build directory `/home/sam/dev/lumi-arch-alpha7.54jdqy08`; official core/extra
  master synchronized, disposable sam copy rebuilt with extra-x86_64-build.
  Build completed successfully. Rust 1:1.100.1-1, FreeType 2.15.0-1,
  HarfBuzz 15.2.0-1 and GCC/libgcc 16.2.1+r23+gd564253eb6c8-1 recorded in BUILDINFO.
- All 388 workspace tests pass, plus 34 exact default renders and 8,160 exact
  font/unit/clock/metric pixel/wire comparisons. Desktop validation and empty-home
  diagnostics pass. A separate clean Git export passes the same 388 tests
  locked/offline, proving fixture tracking independent of the working tree.
- Package `lumi-rust-0.3.0alpha7.g4ddd8dd-1-x86_64.pkg.tar.zst`, **10,241,591 bytes**,
  SHA-256 `6984fdd5046e0e707750335748e3d7ab46b9f3795b9735a6c4b376d91ac0b764`.
  Extracted payload has no Python files/runtime trees; native notices contain
  335 dependency files plus the manifest. ELF needs system text/runtime libraries,
  no FFmpeg or JPEG C codec linkage, and has no RPATH/RUNPATH.
- Extracted help, fonts, Face listing and desktop/system-only diagnostics pass
  with private HOME/XDG paths and PATH=/nonexistent. The explicit optimized
  release-staging/rollback test passes offline without a Python runtime or
  production service startup.
- Namcap has no E records with the previously pinned official SPDX 3.27.0
  identifiers mounted read-only in a private user/mount namespace. Loader/dlopen
  warnings remain. The three srcdir strings are generated GLX/EGL binding panic
  locations, not resource/load paths. Host SPDX data is unchanged. checkpkg is
  skipped because there is no official repository package to compare.
- The installed stable Python owner/package were not replaced. This package
  qualifies the pinned JPEG/AVI checkpoint, not later grayscale work, full-port
  parity, native physical playback, reproducible bytes or official Arch acceptance.

Durable evidence is under `/home/sam/dev/lumi-qualification-20261207/`:
alpha7-clean-chroot-build.log, alpha7-buildinfo.txt, alpha7-payload.txt,
alpha7-elf-dynamic.txt, alpha7-pinned-spdx-namcap.log, alpha7-staging-test.log,
alpha7-help.log, alpha7-doctor.log, alpha7-fonts.log, alpha7-faces.log and
jpeg-avi-clean-export-tests.log. Private profile directories are not published.


## Alpha 8: grayscale and JPEG movie checkpoint (2026-12-07 UTC)

- Pinned source `c3c8a279cbe6c2416e7aad767e9327dbf39dedd4`; archive SHA-256
  `f7f9ff2b6d1f140c9f9c7764158fb224b32fd6a806e83f5111d6eb6c3a1d29c4`.
  Includes render/preview grayscale separation and bounded AVI/MOV/MP4 JPEG
  decoding, full-range preparation, rotations and AVC metadata preservation.
- Official core/extra clean-chroot build completed successfully. Workspace
  checks passed; all 34 default renders and 8,160 pixel/wire variants matched.
  A separate exact-source clean Git export passes all 403 tests locked/offline.
- Package `lumi-rust-0.3.0alpha8.gc3c8a27-1-x86_64.pkg.tar.zst`, **10,287,020 bytes**,
  SHA-256 `300db90afbc098494836980f2d6ff56c26b89c79e43648e0b86cc6ae64d7bdea`.
  Extracted help, fonts, Face listing and desktop/system-only diagnostics pass
  with private HOME/XDG paths and PATH=/nonexistent. The optimized executable
  passes the explicit offline staging test without starting a service.
- Payload has no Python files/runtime trees. ELF needs HarfBuzz, FreeType,
  libgcc, libc, libm and the loader; no FFmpeg/JPEG C codec linkage or
  RPATH/RUNPATH. Native notices include the integer IDCT's upstream attribution.
- Namcap reports no E records with pinned official SPDX 3.27.0 identifiers in
  a private read-only namespace. The ordinary host database still rejects
  Ubuntu-font-1.0; loader/dlopen warnings and missing official checkpkg baseline
  remain as described for alpha 7. Host SPDX data is unchanged.
- This is an isolated package qualification, not a host installation, full-port
  completion, physical native playback qualification or official Arch acceptance.
  The installed stable owner and personal setup were not replaced.

Evidence: `/home/sam/dev/lumi-qualification-20261207/alpha8-package.json`,
`alpha8-buildinfo.txt`, `alpha8-payload.txt`, `alpha8-elf-dynamic.txt`,
`alpha8-pinned-spdx-namcap.log`, `alpha8-staging-test.log`, extracted CLI logs
and `mjpeg-movie-clean-export-tests.log`. The build directory is recorded in
`alpha8-build-path.txt`; the interactive chroot build completed with exit 0.


## Alpha 9: MPEG-4 AVI checkpoint (2026-12-07 UTC)

- Pinned source `a3b38ca350d03cedc06cf8eedb09416beaff41db`; archive SHA-256
  `02bb67ed6b5608592d3ad0cc2f1aedf6325753f784325b4d05e9d7d7ade86361`.
  Includes bounded MPEG-4 AVI decoding, packed picture timing, zero-clock CFR,
  preview/positioning and native cached uploads. Later MOV/MP4 work is separate.
- Official core/extra clean-chroot build succeeds with 412 workspace tests,
  34 exact default renders and 8,160 exact pixel/wire cases. The exact source
  also passes all 412 tests from a clean Git export locked/offline.
- Package `lumi-rust-0.3.0alpha9.ga3b38ca-1-x86_64.pkg.tar.zst`, **10,481,449 bytes**,
  SHA-256 `456058daa1127a5cc7664fe1eaec252e75d39b4cf810956bc6f2e02bef5f0005`.
  Payload has no Python files/runtime trees. Native dependency notices now
  contain 338 files plus manifest, including the added decoder's MIT license
  and compatibility transform's complete LGPL attribution.
- Extracted help, fonts, Face listing and desktop/system-only diagnostics pass
  with private HOME/XDG paths and PATH=/nonexistent. The optimized binary passes
  explicit offline staging verification without starting a service. ELF needs
  system text/runtime libraries, no FFmpeg/JPEG/MPEG C codec linkage, and has no
  RPATH/RUNPATH. The new codec and transform are native Rust.
- Namcap has no E records with the pinned official SPDX 3.27.0 identifier list
  mounted read-only in an isolated namespace. Existing host SPDX, loader/dlopen
  warnings and absent official checkpkg baseline are unchanged.
- This qualifies an isolated artifact, not a host installation, full-port
  completion, physical native playback or acceptance into official Arch repos.
  The stable production owner and personal setup were not replaced.

Evidence under `/home/sam/dev/lumi-qualification-20261207/mpeg4/`:
`alpha9-clean-chroot-build.log`, `alpha9-package.json`, `alpha9-buildinfo.txt`,
`alpha9-payload.txt`, `alpha9-elf-dynamic.txt`, `alpha9-pinned-spdx-namcap.log`,
`alpha9-staging-test.log`, extracted CLI logs and `avi-clean-export-tests.log`.
Build/export locations are recorded in their corresponding path files.


## Alpha 10: MPEG-4 container checkpoint (2026-12-07 UTC)

- Pinned source `a05c602246ee482e871825df66dd8801b94d3575`; archive SHA-256
  `5398d6929f139506434649ccf15349ed5aef4dafadb81f0d6cb833c255853103`.
  Includes qualified MPEG-4 AVI/MOV/MP4/Matroska decoding, timing, previews,
  positioning and native cached uploads. Later qpel investigations are separate.
- Official core/extra clean-chroot build passes all 419 workspace tests,
  34 exact default renders and 8,160 exact pixel/wire comparisons. An exact
  clean Git export also passes all 419 tests locked/offline.
- Package `lumi-rust-0.3.0alpha10.ga05c602-1-x86_64.pkg.tar.zst`, **10,492,455 bytes**,
  SHA-256 `e94c56215a0cf45cd208187eabbc618534e9a718dd5905447f90826055c214f8`.
  Payload has no Python files/runtime trees; notices contain 338 dependency
  files plus manifest, including the native transform's attribution/license.
- Extracted help, fonts, Face listing and desktop/system-only diagnostics pass
  with private HOME/XDG paths and PATH=/nonexistent. Explicit optimized offline
  staging verification passes without starting a service. ELF has no C codec
  dependency or RPATH/RUNPATH; system text/runtime libraries remain required.
- Pinned-SPDX namcap has no E records in the private read-only namespace.
  Existing loader/dlopen warnings and the absent official checkpkg baseline
  remain; host SPDX data is unchanged. This remains an isolated qualification
  artifact, not a host installation or official Arch repository acceptance.
- The installed stable owner and personal setup are unchanged. Whole-port,
  remaining media/desktop/performance parity, physical native playback and
  final Python-source removal gates remain open.

Evidence under `/home/sam/dev/lumi-qualification-20261207/mpeg4/`:
`alpha10-clean-chroot-build.log`, `alpha10-package.json`, `alpha10-buildinfo.txt`,
`alpha10-payload.txt`, `alpha10-elf-dynamic.txt`, `alpha10-pinned-spdx-namcap.log`,
`alpha10-staging-test.log`, extracted CLI logs and
`matroska-clean-export-tests.log`. Corresponding path files retain locations.

## Native alpha 11: Xvid boundary fix and maintenance tools

- Source: `a59e90e032f2b25c67472529066ba16d2b9a1a37`; archive SHA-256:
  `b6005196193187e2476ddc7ecddf0df5c2feeca7f974784fcd54555a91f6faa8`.
  Recipe: `packaging/arch/PKGBUILD.rust`; native installation document unchanged.
- Package: `lumi-rust-0.3.0alpha11.ga59e90e-1-x86_64.pkg.tar.zst`,
  10,491,939 bytes; SHA-256
  `e1605f10198ff6b3b0639086d08be34855795e41c41d96e63177ebd89803c2e4`.
  Built in `/home/sam/dev/lumi-arch-alpha11.a0DiD8Zb` against the isolated
  official core/extra clean chroot. This does not install on the host.
- All 428 workspace tests, the new native community catalog check, 34 default
  render comparisons and 8,160 font/unit/clock/metric pixel/wire comparisons pass.
- Extracted `--help`, `fonts`, `face list` and desktop system-only doctor pass
  with an empty PATH and private HOME. The explicit ignored release test passes
  offline staging, verification and rollback without starting a service.
- Payload contains no Python source/bytecode/wheels or interpreter environment.
  Dependency notices remain 338 files plus manifest. ELF needs only the declared
  text/runtime libraries; no C codec linkage, RPATH or RUNPATH is present.
- Ordinary namcap still encounters the host's stale SPDX identifier database.
  The same read-only pinned official SPDX 3.27.0 namespace reports no E records;
  documented loader/dlopen warnings remain. No host SPDX data was changed.
  Checkpkg has no official repository baseline for this qualification package.
- Later native soak/USB-report work and source/private-installer ownership
  guards are not included in this pinned artifact. Installed package-managed
  executables already refuse private install/rollback; qualify the later guards
  before using a source/extracted executable for private activation or recovery.
  Full-port, native physical playback/recovery/soak, broader parity and final
  Python-source-removal gates remain open. The stable installed owner is unchanged.

Private evidence: `/home/sam/dev/lumi-qualification-20261207/mpeg4/alpha11-*`,
including `alpha11-build.log`, `alpha11-buildinfo.txt`, `alpha11-payload.txt`,
`alpha11-elf.txt`, `alpha11-namcap-pinned-spdx.log`, `alpha11-staging-tests.log`
and extracted CLI outputs. Reproducible bytes and official repository acceptance
are not established by this build.

## Native alpha 12: private uninstallation and owner guards

- Source: `438c18f3b1493102bac454fd11db3c0094f7cb85` (PR #63 merge).
  Source archive SHA-256:
  `77515cabae5aa25c9422a21056e6b192664b6a0ca06d204dfe446a7450fdda93`.
  Native installation document SHA-256:
  `07b653ddbc381c7b6043448d8d8c75b5ce42a548437fc45ac26afc8ef7a2dd62`.
- Artifact: `lumi-rust-0.3.0alpha12.g438c18f-1-x86_64.pkg.tar.zst`,
  10,526,790 bytes, SHA-256
  `2894afba68df86cab0f74e25fe6ff977abd0696a49243cfd8294cc547f059b22`.
  Build directory: `/home/sam/dev/lumi-arch-alpha12.9nDdJtvw`.
- Updated official core/extra clean-chroot build passes all 448 workspace tests,
  the native catalog check, 34 exact default render comparisons and 8,160 exact
  pixel/wire comparisons. Source and extra-document checksums are verified.
- Extracted `--help`, `fonts`, `face list` and desktop system-only doctor pass
  with empty PATH/private HOME. Four process-level uninstall cases also pass
  against the actual extracted executable through `LUMI_NATIVE_RELEASE`, with
  private files, mock systemctl and an explicitly nonexistent device path.
- The explicit release-artifact lifecycle case stages two private installs,
  verifies both selection pointers, rolls back to the first, then uninstalls,
  retaining settings and media. Privileged/system operations are stubbed and
  no live owner is activated in this offline lifecycle. The normal staging
  verification test also passes. The artifact-selection harness and lifecycle
  case pass on Rust 1.88; targeted strict Clippy passes. They are test-harness
  additions after the pinned product source, not extra code in the artifact.
- Installed only in the disposable build chroot, the native pacman copy refuses
  `uninstall --purge --keep-udev --keep-linger` before creating private data.
  A second case retains existing config/media markers and the packaged binary
  checksum. Pacman reports 373 package files, zero missing. Host Lumi remains rc20.
- Payload has no Python source/bytecode/wheels/interpreter environment and
  retains 338 dependency notice files plus manifest. ELF needs the declared
  text/runtime libraries, with no C codec linkage, RPATH or RUNPATH.
- Host SPDX data remains unchanged. Read-only pinned official SPDX 3.27.0
  namcap has no E records; normal namcap still encounters stale license data,
  and documented loader/dlopen warnings remain. Checkpkg has no official
  repository package baseline. Reproducible bytes, official repository entry,
  actual privileged host cleanup and native physical lifecycle remain unproven.

Evidence: `/home/sam/dev/lumi-qualification-20261224/uninstall/alpha12-*`,
including build/buildinfo/payload/ELF outputs, CLI and private lifecycle logs,
installed-package guard/integrity log, pinned-SPDX namcap and package JSON.
The current host owner was not stopped or replaced for any of these checks.
