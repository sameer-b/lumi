# Stored JPEG pipeline

Independent Pillow 13.0.0/libjpeg-turbo 3.2.0 captures, 2026-12-07.
Six progressive quality-92 JPEGs: 641x509 and 509x641, RGB, grayscale and CMYK.
Original RGB pattern per channel p: `(x*73+y*29+p*41+(x*y%17)*13)%256`.
Modes are Pillow conversions of that pattern, saved with default sampling.
Each source is rotated clockwise 0/90/180/270, converted to RGB, thumbnailed
with Pillow's default filter/reducing_gap to 480x480 without upscaling, then
saved as quality-92 default-sampling JPEG. JSON pins compressed source hashes,
complete prepared RGB hashes, dimensions and complete final JPEG hashes.
All 24 pipeline outputs match, including decode, rotation, thumbnail and encode.
No runtime/reference-generation Python is part of these fixtures or tests.
