//! Bounded frame-rate fallback for duration-less VP8 Matroska packets.
use crate::mp4_source::Sample;
const DENOMINATOR: f64 = 12012.0;
struct Candidate {
    numerator: u32,
    moments: [[f64; 2]; 2],
    active: bool,
}
fn variance(moments: [f64; 2], count: f64) -> f64 {
    moments[1] / count - (moments[0] / count).powi(2)
}
fn gcd(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // Probe count is capped at forty; checked output is clamped to a positive u32 duration.
pub(crate) fn duration(samples: &[Sample], timescale: u32) -> u32 {
    if timescale == 0 || (5..101).contains(&timescale) {
        return 1;
    }
    let numerators = (1..=360)
        .map(|n| n * 1001)
        .chain((31..=60).map(|n| n * 12012))
        .chain([80, 120, 240].map(|n| n * 12012))
        .chain([24, 30, 60, 12, 15, 48].map(|n| n * 12000));
    let mut candidates: Vec<_> = numerators
        .map(|numerator| Candidate {
            numerator,
            moments: [[0.0; 2]; 2],
            active: true,
        })
        .collect();
    let mut count = 0_u32;
    let mut duration_sum = 0.0;
    let mut common = 0;
    let maximum = if timescale < 2000 { 40 } else { 20 };
    let origin = samples.first().map_or(0, |s| s.pts);
    for pair in samples.windows(2) {
        let delta = i128::from(pair[1].pts) - i128::from(pair[0].pts);
        if delta <= 0 {
            continue;
        }
        let seconds = pair[1].pts as f64 / f64::from(timescale);
        for candidate in candidates.iter_mut().filter(|c| c.active) {
            let ticks = seconds * f64::from(candidate.numerator) / DENOMINATOR;
            for (phase, moments) in candidate.moments.iter_mut().enumerate() {
                let shift = f64::from(u32::try_from(phase).unwrap()) / 2.0;
                let error = ticks - (ticks + shift).round_ties_even() + shift;
                moments[0] += error;
                moments[1] += error * error;
            }
        }
        count += 1;
        duration_sum += delta as f64;
        if count > 3 {
            common = gcd(common, u64::try_from(delta).unwrap_or(u64::MAX));
        }
        if count.is_multiple_of(10) {
            for candidate in &mut candidates {
                if variance(candidate.moments[0], f64::from(count)) > 0.04
                    && variance(candidate.moments[1], f64::from(count)) > 0.04
                {
                    candidate.active = false;
                }
            }
        }
        if count >= maximum
            || i128::from(pair[1].pts) - i128::from(origin) > i128::from(timescale) * 5
        {
            break;
        }
    }
    if count > 15 && common > u64::from((timescale / 500).max(1)) {
        return u32::try_from(common).unwrap_or(u32::MAX).max(1);
    }
    if count <= 1 {
        return 1;
    }
    let average = duration_sum / f64::from(timescale) / f64::from(count);
    let mut best_error = 0.01;
    let mut selected = 0;
    for candidate in candidates
        .iter()
        .filter(|c| c.active && c.numerator >= 12012)
    {
        let rate = f64::from(candidate.numerator) / DENOMINATOR;
        if average < 0.8 / rate {
            continue;
        }
        for moments in candidate.moments {
            let error = variance(moments, f64::from(count));
            if error < best_error && best_error > 1e-9 {
                best_error = error;
                selected = candidate.numerator;
            }
        }
    }
    if selected == 0 || f64::from(selected) / DENOMINATOR >= 1.01 * f64::from(timescale) {
        return 1;
    }
    (f64::from(timescale) * DENOMINATOR / f64::from(selected))
        .round()
        .clamp(1.0, f64::from(u32::MAX)) as u32
}
#[cfg(test)]
mod tests {
    use super::*;
    fn samples(points: &[i64]) -> Vec<Sample> {
        points
            .iter()
            .map(|&pts| Sample {
                visible: true,
                offset: 0,
                size: 0,
                dts: 0,
                pts,
                duration: 0,
                sync: false,
            })
            .collect()
    }
    #[test]
    fn duration_fallback_matches_reference_constant_and_variable_rate_probes() {
        let points: Vec<_> = (0..24).map(|n| (n * 1000 + 12) / 24).collect();
        assert_eq!(duration(&samples(&points), 1000), 42);
        assert_eq!(duration(&samples(&[0, 83, 250, 583, 917]), 1000), 167);
        assert_eq!(duration(&[], 1000), 1);
    }
}
