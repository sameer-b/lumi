# Shared native sampling reference

The existing bicubic-regions.json captures moved unchanged from lumi-media when
its qualified pixel samplers were extracted into lumi-resample. Media and Face
rendering share this small pixel-only crate; neither gains a dependency on the
other's service, GUI, decoder or protocol orchestration.

rgba-resize.json adds 396 independent Pillow 13.0.0 RGBA resize hashes: twelve
source geometries, three opaque/random-alpha/alpha-ramp patterns, and eleven
output sizes. Cases cover 1-pixel axes, odd sizes, enlargement, reduction, mixed
axis scaling and horizontal/vertical 1920-pixel tile seams. Source bytes and
hashes are committed, using a fixed public random seed (20261205). Rust reruns
the checks without Python or Pillow.

The expanded corpus exposed Pillow 13's adaptive pass order: vertical filtering
comes first when positive height reduction exceeds twice width reduction.
The sampler expresses that order by exchanging logical axes, without copying
the full source image, and writes pixels in their original orientation. Fixed
22-bit coefficients, intermediate byte rounding and premultiplied alpha retain
the captured output. Existing region, video-plane and GIF chroma checks remain
unchanged. Video/GIF retain their separately qualified B=0, C=0.6 filter.

The complete RGBA wrapper caps input/output axes at 4096 and areas at 4×1024²
pixels. Larger outputs are assembled from bounded regions; each region keeps
at most a 4 MiB horizontal-row data cache. Invalid geometry rejects before
output allocation. Upstream attribution is retained in ../NOTICE-Pillow and is
included by the native dependency-notice collector.
