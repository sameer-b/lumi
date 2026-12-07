// SPDX-License-Identifier: LGPL-2.1-or-later
// Rust translation of FFmpeg simple_idct_template.c (8-bit transform).
// Copyright (c) 2001 Michael Niedermayer <michaelni@gmx.at>
// See ../../NOTICE-FFmpeg for upstream attribution and permission text.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
// Casts deliberately reproduce the reference's wrapping 16/32-bit intermediates.
pub(super) const ORDER: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
fn transform(v: [i64; 8], round: i64, shift: u32) -> [i64; 8] {
    let [x0, x1, x2, x3, x4, x5, x6, x7] = v;
    let a0 = 16383 * x0 + round + 21407 * x2 + 16383 * x4 + 8867 * x6;
    let a1 = 16383 * x0 + round + 8867 * x2 - 16383 * x4 - 21407 * x6;
    let a2 = 16383 * x0 + round - 8867 * x2 - 16383 * x4 + 21407 * x6;
    let a3 = 16383 * x0 + round - 21407 * x2 + 16383 * x4 - 8867 * x6;
    let b0 = 22725 * x1 + 19266 * x3 + 12873 * x5 + 4520 * x7;
    let b1 = 19266 * x1 - 4520 * x3 - 22725 * x5 - 12873 * x7;
    let b2 = 12873 * x1 - 22725 * x3 + 4520 * x5 + 19266 * x7;
    let b3 = 4520 * x1 - 12873 * x3 + 19266 * x5 - 22725 * x7;
    [
        a0 + b0,
        a1 + b1,
        a2 + b2,
        a3 + b3,
        a3 - b3,
        a2 - b2,
        a1 - b1,
        a0 - b0,
    ]
    .map(|x| i64::from((x as i32) >> shift))
}
pub(super) fn idct(mut block: [i16; 64]) -> [u8; 64] {
    for y in 0..8 {
        let row: [i64; 8] = std::array::from_fn(|x| i64::from(block[y * 8 + x]));
        let out = if row[1..].iter().all(|&x| x == 0) {
            [row[0] * 8; 8]
        } else {
            transform(row, 1024, 11)
        };
        for x in 0..8 {
            block[y * 8 + x] = out[x] as i16;
        }
    }
    let mut out = [0; 64];
    for x in 0..8 {
        let col = std::array::from_fn(|y| i64::from(block[y * 8 + x]));
        let values = transform(col, 16383 * 32, 20);
        for y in 0..8 {
            out[y * 8 + x] = values[y].clamp(0, 255) as u8;
        }
    }
    out
}
