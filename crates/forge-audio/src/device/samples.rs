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

    use rstest::rstest;

    use super::*;

    const LEVEL_TOLERANCE: f32 = 1e-5;
    const SOURCE: [i16; 3] = [i16::MIN, 0, 0x4000];
    const OVERSIZED_BY: usize = 3;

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
        #[case::i32(|| assert_scaled::<i32>([i32::MIN, 0, 0x4000_0000]))]
        #[case::u16(|| assert_scaled::<u16>([0, 0x8000, 0xC000]))]
        #[case::f32(|| assert_scaled::<f32>([-1.0, 0.0, 0.5]))]
        fn writes_source_at_full_scale(#[case] check: fn()) {
            check();
        }

        #[rstest]
        #[case::i32(|| assert_silence_after_source::<i32>(0))]
        #[case::u16(|| assert_silence_after_source::<u16>(0x8000))]
        #[case::f32(|| assert_silence_after_source::<f32>(0.0))]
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
        #[case::i32(|| levels::<i32>(0, 0x4000_0000, i32::MIN))]
        #[case::u16(|| levels::<u16>(0x8000, 0xC000, 0))]
        #[case::f32(|| levels::<f32>(0.0, 0.5, -1.0))]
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
