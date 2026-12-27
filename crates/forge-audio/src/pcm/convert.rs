use rubato::audioadapter::Adapter;
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Async, FixedAsync, PolynomialDegree, Resampler};

use crate::error::AudioError;

const I16_DECODE_SCALE: f32 = 32768.0;
const I16_ENCODE_SCALE: f32 = 32767.0;

pub(crate) fn resample(
    src: &[i16],
    src_rate: u32,
    dst_rate: u32,
    channels: u16,
) -> Result<Vec<i16>, AudioError> {
    if src_rate == dst_rate {
        return Ok(src.to_vec());
    }
    if src.is_empty() {
        return Ok(Vec::new());
    }

    if channels == 0 {
        return Err(AudioError::Resample("buffer has zero channels".into()));
    }
    let ch = usize::from(channels);
    let frame_count = src.len() / ch;
    if frame_count == 0 {
        return Ok(Vec::new());
    }

    let waves_in: Vec<Vec<f32>> = (0..ch)
        .map(|c| {
            (0..frame_count)
                .map(|f| f32::from(src[f * ch + c]) / I16_DECODE_SCALE)
                .collect()
        })
        .collect();

    let ratio = f64::from(dst_rate) / f64::from(src_rate);

    let mut resampler = Async::<f32>::new_poly(
        ratio,
        2.0,
        PolynomialDegree::Septic,
        frame_count,
        ch,
        FixedAsync::Input,
    )
    .map_err(|e| AudioError::Resample(e.to_string()))?;

    let input_adapter = SequentialSliceOfVecs::new(waves_in.as_slice(), ch, frame_count)
        .map_err(|e| AudioError::Resample(e.to_string()))?;

    let output = resampler
        .process(&input_adapter, None)
        .map_err(|e| AudioError::Resample(e.to_string()))?;

    let out_frames = output.frames();
    let mut out = Vec::with_capacity(out_frames * ch);
    for frame_idx in 0..out_frames {
        for c in 0..ch {
            let s = output
                .read_sample(c, frame_idx)
                .unwrap_or(0.0)
                .clamp(-1.0, 1.0);
            out.push((s * I16_ENCODE_SCALE) as i16);
        }
    }

    Ok(out)
}

const STEREO: u16 = 2;
const MONO: u16 = 1;
const SIDE: f32 = 1.0;
const MIX: f32 = std::f32::consts::FRAC_1_SQRT_2;
const MUTE: f32 = 0.0;

type Gains = (f32, f32);

const LEFT: Gains = (SIDE, MUTE);
const RIGHT: Gains = (MUTE, SIDE);
const CENTER: Gains = (MIX, MIX);
const SURROUND_LEFT: Gains = (MIX, MUTE);
const SURROUND_RIGHT: Gains = (MUTE, MIX);
const LFE: Gains = (MUTE, MUTE);

fn stereo_downmix(src_channels: usize) -> Option<&'static [Gains]> {
    match src_channels {
        3 => Some(&[LEFT, RIGHT, CENTER]),
        4 => Some(&[LEFT, RIGHT, SURROUND_LEFT, SURROUND_RIGHT]),
        5 => Some(&[LEFT, RIGHT, CENTER, SURROUND_LEFT, SURROUND_RIGHT]),
        6 => Some(&[LEFT, RIGHT, CENTER, LFE, SURROUND_LEFT, SURROUND_RIGHT]),
        7 => Some(&[
            LEFT,
            RIGHT,
            CENTER,
            LFE,
            CENTER,
            SURROUND_LEFT,
            SURROUND_RIGHT,
        ]),
        8 => Some(&[
            LEFT,
            RIGHT,
            CENTER,
            LFE,
            SURROUND_LEFT,
            SURROUND_RIGHT,
            SURROUND_LEFT,
            SURROUND_RIGHT,
        ]),
        _ => None,
    }
}

fn downmix_frame_to_stereo(frame: &[i16], mix: &[Gains], norm: f32) -> [i16; 2] {
    let (left, right) = frame
        .iter()
        .zip(mix)
        .fold((0.0_f32, 0.0_f32), |(l, r), (&sample, &(gl, gr))| {
            (l + f32::from(sample) * gl, r + f32::from(sample) * gr)
        });
    let clamp = |v: f32| (v * norm).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    [clamp(left), clamp(right)]
}

pub(crate) fn remix(src: &[i16], src_channels: u16, dst_channels: u16) -> Vec<i16> {
    if src_channels == dst_channels {
        return src.to_vec();
    }
    if src.is_empty() || src_channels == 0 || dst_channels == 0 {
        return Vec::new();
    }

    let src_ch = usize::from(src_channels);
    let dst_ch = usize::from(dst_channels);
    let frames = src.len() / src_ch;
    let mut out = Vec::with_capacity(frames * dst_ch);

    if dst_channels == STEREO
        && let Some(mix) = stereo_downmix(src_ch)
    {
        let norm = 1.0 / mix.iter().map(|&(l, r)| l.max(r)).sum::<f32>().max(SIDE);
        for frame in src.chunks_exact(src_ch) {
            out.extend(downmix_frame_to_stereo(frame, mix, norm));
        }
        return out;
    }

    for frame in src.chunks_exact(src_ch) {
        for d in 0..dst_ch {
            let sample = if dst_channels == MONO {
                let sum: i32 = frame.iter().map(|&s| i32::from(s)).sum();
                (sum / i32::from(src_channels)) as i16
            } else if src_channels == MONO {
                frame[0]
            } else if d < src_ch {
                frame[d]
            } else {
                0
            };
            out.push(sample);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod resample {
        use super::*;

        const TONE_HZ: f64 = 440.0;
        const PEAK: f64 = 16_000.0;
        const EDGE_DIVISOR: usize = 10;

        fn sine(frames: usize, tone_hz: f64, rate: u32, peak: f64) -> Vec<i16> {
            (0..frames)
                .map(|frame| {
                    let phase = std::f64::consts::TAU * tone_hz * frame as f64 / f64::from(rate);
                    (phase.sin() * peak) as i16
                })
                .collect()
        }

        fn rising_zero_crossings(samples: &[i16]) -> usize {
            samples
                .windows(2)
                .filter(|pair| pair[0] < 0 && pair[1] >= 0)
                .count()
        }

        fn settled_sine(src_rate: u32, dst_rate: u32) -> Vec<i16> {
            let input = sine(src_rate as usize, TONE_HZ, src_rate, PEAK);
            let output = resample(&input, src_rate, dst_rate, 1).unwrap();
            let edge = output.len() / EDGE_DIVISOR;
            output[edge..output.len() - edge].to_vec()
        }

        #[test]
        fn same_rate_is_identity() {
            let input: Vec<i16> = (0..100).map(|i| i as i16).collect();
            let output = resample(&input, 44_100, 44_100, 1).unwrap();
            assert_eq!(output, input);
        }

        #[test]
        fn keeps_duration_across_rates() {
            let frames = 2_205_usize;
            let input: Vec<i16> = (0..frames).map(|i| i as i16).collect();

            let resampled = resample(&input, 22_050, 48_000, 1).unwrap();

            let expected_frames = (frames as f64 * 48_000.0 / 22_050.0) as usize;
            let tolerance = (expected_frames as f64 * 0.02) as usize + 2;
            assert!(
                resampled.len().abs_diff(expected_frames) <= tolerance,
                "expected ~{expected_frames} frames, got {}",
                resampled.len(),
            );
        }

        #[rstest]
        #[case::up(22_050, 48_000)]
        #[case::down(48_000, 22_050)]
        fn sine_keeps_its_pitch(#[case] src_rate: u32, #[case] dst_rate: u32) {
            let settled = settled_sine(src_rate, dst_rate);

            let expected = settled.len() as f64 * TONE_HZ / f64::from(dst_rate);
            let crossings = rising_zero_crossings(&settled);
            assert!(
                crossings.abs_diff(expected.round() as usize) <= 1,
                "{crossings} crossings, expected about {expected}"
            );
        }

        #[rstest]
        #[case::up(22_050, 48_000)]
        #[case::down(48_000, 22_050)]
        fn sine_keeps_its_peak(#[case] src_rate: u32, #[case] dst_rate: u32) {
            let settled = settled_sine(src_rate, dst_rate);

            let peak = settled
                .iter()
                .map(|s| f64::from(*s).abs())
                .fold(0.0, f64::max);
            assert!((peak - PEAK).abs() <= 800.0, "peak {peak}");
        }

        #[test]
        fn empty_input_is_empty() {
            assert!(resample(&[], 22_050, 48_000, 1).unwrap().is_empty());
        }

        #[test]
        fn rejects_zero_channels_when_rates_differ() {
            let result = resample(&[1, 2, 3, 4], 22_050, 48_000, 0);
            assert!(matches!(result, Err(AudioError::Resample(_))));
        }
    }

    mod remix {
        use std::f32::consts::FRAC_1_SQRT_2;

        use super::*;

        const FULL: i16 = 10_000;

        fn impulse_frame(channels: usize, hot: usize) -> Vec<i16> {
            let mut frame = vec![0; channels];
            frame[hot] = FULL;
            frame
        }

        fn assert_near(actual: i16, expected: f32) {
            assert!(
                (f32::from(actual) - expected).abs() <= 1.0,
                "got {actual}, expected about {expected}"
            );
        }

        #[rstest]
        #[case::mono_to_stereo_duplicates(vec![100, 200, 300], 1, 2, vec![100, 100, 200, 200, 300, 300])]
        #[case::same_layout_is_identity(vec![1, 2, 3, 4], 2, 2, vec![1, 2, 3, 4])]
        #[case::stereo_to_mono_averages(vec![100, 200, 300, 400], 2, 1, vec![150, 350])]
        #[case::pads_missing_channels_with_silence(vec![100, 200], 2, 4, vec![100, 200, 0, 0])]
        #[case::drops_trailing_channels_without_stereo_downmix(
            vec![10, 20, 30, 40, 50, 60, 70, 80],
            4,
            3,
            vec![10, 20, 30, 50, 60, 70],
        )]
        #[case::layout_without_matrix_keeps_first_two_channels((1..=9).collect(), 9, 2, vec![1, 2])]
        fn converts_source_layout_onto_target_layout(
            #[case] samples: Vec<i16>,
            #[case] source_channels: u16,
            #[case] target_channels: u16,
            #[case] expected: Vec<i16>,
        ) {
            assert_eq!(remix(&samples, source_channels, target_channels), expected);
        }

        #[rstest]
        #[case::front_left(0, 1.0, 0.0)]
        #[case::front_right(1, 0.0, 1.0)]
        #[case::center(2, FRAC_1_SQRT_2, FRAC_1_SQRT_2)]
        #[case::lfe(3, 0.0, 0.0)]
        #[case::surround_left(4, FRAC_1_SQRT_2, 0.0)]
        #[case::surround_right(5, 0.0, FRAC_1_SQRT_2)]
        fn five_one_to_stereo_routes_channel_to_its_side(
            #[case] hot: usize,
            #[case] left_weight: f32,
            #[case] right_weight: f32,
        ) {
            let norm = 1.0 / (1.0 + 1.0 + 3.0 * FRAC_1_SQRT_2);
            let full = f32::from(FULL);

            let out = remix(&impulse_frame(6, hot), 6, 2);

            assert_eq!(out.len(), 2);
            assert_near(out[0], full * left_weight * norm);
            assert_near(out[1], full * right_weight * norm);
        }

        #[test]
        fn five_one_to_stereo_never_clips_at_full_scale() {
            let out = remix(&[i16::MAX; 6], 6, 2);
            assert_eq!(out.len(), 2);
            assert_eq!(out[0], out[1]);
            assert!(out[0] > 0 && out[0] < i16::MAX);
        }

        #[rstest]
        #[case::left_rear(6, (1, 0))]
        #[case::right_rear(7, (0, 1))]
        fn seven_one_rear_channel_folds_to_its_own_side(
            #[case] hot: usize,
            #[case] expected_signs: (i16, i16),
        ) {
            let out = remix(&impulse_frame(8, hot), 8, 2);
            assert_eq!((out[0].signum(), out[1].signum()), expected_signs);
        }

        #[test]
        fn three_channels_to_stereo_folds_third_into_both_sides() {
            let out = remix(&impulse_frame(3, 2), 3, 2);
            assert!(out[0] > 0);
            assert_eq!(out[0], out[1]);
        }

        #[rstest]
        #[case::zero_source_channels(0, 2)]
        #[case::zero_target_channels(2, 0)]
        fn zero_channels_yield_nothing(#[case] source: u16, #[case] target: u16) {
            assert!(remix(&[1, 2, 3, 4], source, target).is_empty());
        }
    }
}
