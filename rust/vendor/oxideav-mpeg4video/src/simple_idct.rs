// SPDX-License-Identifier: LGPL-2.1-or-later
// Rust translation of FFmpeg simple_idct_template.c (8-bit transform).
// Copyright (c) 2001 Michael Niedermayer <michaelni@gmx.at>
// See ../NOTICE-FFmpeg for upstream attribution and permission text.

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
pub(crate) fn simple_raw(coefficients: &[[i32; 8]; 8]) -> [[i32; 8]; 8] {
    let mut block: [[i16; 8]; 8] =
        std::array::from_fn(|y| std::array::from_fn(|x| coefficients[y][x] as i16));
    for row in &mut block {
        let input = row.map(i64::from);
        let values = if input[1..].iter().all(|&v| v == 0) {
            [input[0] * 8; 8]
        } else {
            transform(input, 1024, 11)
        };
        *row = values.map(|v| v as i16);
    }
    let mut out = [[0; 8]; 8];
    for x in 0..8 {
        let values = transform(
            std::array::from_fn(|y| i64::from(block[y][x])),
            16383 * 32,
            20,
        );
        for y in 0..8 {
            out[y][x] = values[y] as i32;
        }
    }
    out
}
