use cpal::{FromSample, Sample};

pub(crate) fn write_frames<T: Sample + FromSample<i16>>(source: &[i16], frames: &mut [T]) {
    for (slot, &sample) in frames.iter_mut().zip(source) {
        *slot = T::from_sample(sample);
    }
    let written = source.len().min(frames.len());
    frames[written..].fill(T::EQUILIBRIUM);
}

pub(crate) fn peak<T>(input: &[T]) -> f32
where
    T: Copy,
    f32: FromSample<T>,
{
    input.iter().fold(0.0f32, |loudest, sample| {
        loudest.max(<f32 as FromSample<T>>::from_sample_(*sample).abs())
    })
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use cpal::{I24, U24};
    use rstest::rstest;

    use super::*;

    const LEVEL_TOLERANCE: f32 = 1e-5;
    const SOURCE: [i16; 3] = [i16::MIN, 0, 0x4000];
    const OVERSIZED_BY: usize = 3;

    fn i24(value: i32) -> I24 {
        I24::new(value).unwrap()
    }

    fn u24(value: i32) -> U24 {
        U24::new(value).unwrap()
    }

    fn written<T>() -> Vec<T>
    where
        T: Sample + FromSample<i16>,
    {
        let mut frames = vec![T::from_sample(i16::MAX); SOURCE.len() + OVERSIZED_BY];
        write_frames(&SOURCE, &mut frames);
        frames
    }

    fn assert_scaled<T>(expected: [T; 3])
    where
        T: Sample + FromSample<i16> + Debug,
    {
        assert_eq!(written::<T>()[..SOURCE.len()], expected);
    }

    fn assert_silence_after_source<T>(silence: T)
    where
        T: Sample + FromSample<i16> + Debug,
    {
        assert_eq!(written::<T>()[SOURCE.len()..], [silence; OVERSIZED_BY]);
    }

    mod write_frames {
        use super::*;

        #[rstest]
        #[case::i8(|| assert_scaled::<i8>([i8::MIN, 0, 0x40]))]
        #[case::i16(|| assert_scaled::<i16>(SOURCE))]
        #[case::i24(|| assert_scaled::<I24>([i24(-0x80_0000), i24(0), i24(0x40_0000)]))]
        #[case::i32(|| assert_scaled::<i32>([i32::MIN, 0, 0x4000_0000]))]
        #[case::i64(|| assert_scaled::<i64>([i64::MIN, 0, 0x4000_0000_0000_0000]))]
        #[case::u8(|| assert_scaled::<u8>([0, 0x80, 0xC0]))]
        #[case::u16(|| assert_scaled::<u16>([0, 0x8000, 0xC000]))]
        #[case::u24(|| assert_scaled::<U24>([u24(0), u24(0x80_0000), u24(0xC0_0000)]))]
        #[case::u32(|| assert_scaled::<u32>([0, 0x8000_0000, 0xC000_0000]))]
        #[case::u64(|| assert_scaled::<u64>([0, 0x8000_0000_0000_0000, 0xC000_0000_0000_0000]))]
        #[case::f32(|| assert_scaled::<f32>([-1.0, 0.0, 0.5]))]
        #[case::f64(|| assert_scaled::<f64>([-1.0, 0.0, 0.5]))]
        fn writes_source_at_full_scale(#[case] check: fn()) {
            check();
        }

        #[rstest]
        #[case::i8(|| assert_silence_after_source::<i8>(0))]
        #[case::i16(|| assert_silence_after_source::<i16>(0))]
        #[case::i24(|| assert_silence_after_source::<I24>(i24(0)))]
        #[case::i32(|| assert_silence_after_source::<i32>(0))]
        #[case::i64(|| assert_silence_after_source::<i64>(0))]
        #[case::u8(|| assert_silence_after_source::<u8>(0x80))]
        #[case::u16(|| assert_silence_after_source::<u16>(0x8000))]
        #[case::u24(|| assert_silence_after_source::<U24>(u24(0x80_0000)))]
        #[case::u32(|| assert_silence_after_source::<u32>(0x8000_0000))]
        #[case::u64(|| assert_silence_after_source::<u64>(0x8000_0000_0000_0000))]
        #[case::f32(|| assert_silence_after_source::<f32>(0.0))]
        #[case::f64(|| assert_silence_after_source::<f64>(0.0))]
        fn fills_frames_past_source_with_format_silence(#[case] check: fn()) {
            check();
        }

        #[test]
        fn short_destination_takes_what_fits() {
            let mut frames = [0_i16; 2];

            write_frames(&[1, 2, 3], &mut frames);

            assert_eq!(frames, [1, 2]);
        }

        #[test]
        fn empty_source_silences_whole_destination() {
            let mut frames = [0_u8; 4];

            write_frames(&[], &mut frames);

            assert_eq!(frames, [0x80; 4]);
        }
    }

    fn levels<T>(silence: T, half: T, full: T) -> [f32; 3]
    where
        T: Copy,
        f32: FromSample<T>,
    {
        [
            peak(&[silence, silence]),
            peak(&[silence, half]),
            peak(&[half, full, silence]),
        ]
    }

    mod peak {
        use super::*;

        #[rstest]
        #[case::i8(|| levels::<i8>(0, 0x40, i8::MIN))]
        #[case::i16(|| levels::<i16>(0, 0x4000, i16::MIN))]
        #[case::i24(|| levels(i24(0), i24(0x40_0000), i24(-0x80_0000)))]
        #[case::i32(|| levels::<i32>(0, 0x4000_0000, i32::MIN))]
        #[case::i64(|| levels::<i64>(0, 0x4000_0000_0000_0000, i64::MIN))]
        #[case::u8(|| levels::<u8>(0x80, 0xC0, 0))]
        #[case::u16(|| levels::<u16>(0x8000, 0xC000, 0))]
        #[case::u24(|| levels(u24(0x80_0000), u24(0xC0_0000), u24(0)))]
        #[case::u32(|| levels::<u32>(0x8000_0000, 0xC000_0000, 0))]
        #[case::u64(|| levels::<u64>(0x8000_0000_0000_0000, 0xC000_0000_0000_0000, 0))]
        #[case::f32(|| levels::<f32>(0.0, 0.5, -1.0))]
        #[case::f64(|| levels::<f64>(0.0, 0.5, -1.0))]
        fn measures_every_format_on_unit_scale(#[case] measure: fn() -> [f32; 3]) {
            for (measured, expected) in measure().into_iter().zip([0.0, 0.5, 1.0]) {
                assert!(
                    (measured - expected).abs() < LEVEL_TOLERANCE,
                    "measured {measured}, expected {expected}"
                );
            }
        }

        #[rstest]
        #[case::only_nan(&[f32::NAN], 0.0)]
        #[case::nan_first(&[f32::NAN, 0.25], 0.25)]
        #[case::nan_last(&[0.25, f32::NAN], 0.25)]
        #[case::nan_between(&[-0.25, f32::NAN, 0.125], 0.25)]
        fn ignores_nan_anywhere_in_block(#[case] block: &[f32], #[case] expected: f32) {
            assert_eq!(peak(block), expected);
        }

        #[test]
        fn empty_block_measures_silence() {
            assert_eq!(peak::<i16>(&[]), 0.0);
        }
    }
}
