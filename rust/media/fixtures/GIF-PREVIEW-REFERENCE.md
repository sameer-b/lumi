# GIF preview reference

The four `preview-*.gif` files are synthetic 16x16 red/blue frames generated on
2026-12-05 with Pillow. They contain 10 ms and 20 ms nominal holds. `once` omits
an application loop extension; `infinite`, `repeat-one` and `repeat-two` use
Netscape repeat values 0, 1 and 2 respectively. No personal media is included.

The stable installed application's PySide6 `QMovie` was exercised in an isolated
offscreen Qt application. `frameChanged`, `nextFrameDelay`, `loopCount` and
`finished` were observed with a two-second watchdog; no Lumi service or panel was
opened. The observed sequences were:

| File | Qt loopCount | Displayed frame indices | Nominal displayed delays |
| --- | --- | --- | --- |
| preview-once.gif | 0 | 0, 1, then finished | 100 ms, 20 ms |
| preview-infinite.gif | -1 | 0, 1 repeated; sampled eight changes | 100 ms, 20 ms |
| preview-repeat-one.gif | 1 | 0, 1, 0, 1, then finished | 100 ms, 20 ms |
| preview-repeat-two.gif | 2 | 0, 1, 0, 1, 0, 1, then finished | 100 ms, 20 ms |

Qt's first `nextFrameDelay` in the cold initial case was 94 ms after loading
costs; subsequent cycles reported the nominal 100 ms. Sub-20 ms GIF holds map to
100 ms for preview. This is distinct from the FFmpeg GIF upload conversion rule,
which retains an explicit 10 ms delay. The Rust tests use committed fixture
bytes, execute neither Qt nor Python, preserve finite completion, and do not
silently truncate oversized animations. Broader disposal/transparency cases and
physical playback remain qualification work.
