use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcmBuffer {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl PcmBuffer {
    pub fn new(samples: Vec<i16>, sample_rate: u32, channels: u16) -> Self {
        Self {
            samples,
            sample_rate,
            channels,
        }
    }

    pub fn from_s16le(bytes: &[u8], sample_rate: u32, channels: u16) -> Self {
        let (pairs, _) = bytes.as_chunks::<{ size_of::<i16>() }>();
        let samples = pairs.iter().copied().map(i16::from_le_bytes).collect();
        Self::new(samples, sample_rate, channels)
    }

    pub fn frame_count(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        let frames = self.frame_count() as u64;
        frames * 1000 / u64::from(self.sample_rate)
    }

    pub fn apply_gain(&mut self, gain: f32) {
        if (gain - 1.0_f32).abs() < f32::EPSILON {
            return;
        }
        for s in &mut self.samples {
            *s = (*s as f32 * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        }
    }

    pub fn truncate_to_secs(&mut self, secs: u32) {
        if secs == 0 || self.sample_rate == 0 || self.channels == 0 {
            return;
        }
        let max_frames = u64::from(secs) * u64::from(self.sample_rate);
        let max_samples = max_frames.saturating_mul(u64::from(self.channels));
        let max_samples = max_samples.min(self.samples.len() as u64) as usize;
        self.samples.truncate(max_samples);
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn ramp(len: usize, sample_rate: u32, channels: u16) -> PcmBuffer {
        PcmBuffer::new((0..len).map(|i| i as i16).collect(), sample_rate, channels)
    }

    mod from_s16le {
        use super::*;

        #[rstest]
        #[case::empty(&[], &[])]
        #[case::ordered_pairs(&[0x34, 0x12, 0xff, 0xff], &[0x1234, -1])]
        #[case::range_extremes(&[0x00, 0x80, 0xff, 0x7f], &[i16::MIN, i16::MAX])]
        fn decodes_little_endian_pairs(#[case] bytes: &[u8], #[case] samples: &[i16]) {
            assert_eq!(
                PcmBuffer::from_s16le(bytes, 24_000, 2),
                PcmBuffer::new(samples.to_vec(), 24_000, 2)
            );
        }

        #[rstest]
        #[case::lone_byte(&[0x7f], &[])]
        #[case::after_pairs(&[0x00, 0x80, 0xff, 0x7f, 0x7f], &[i16::MIN, i16::MAX])]
        fn drops_trailing_odd_byte(#[case] bytes: &[u8], #[case] samples: &[i16]) {
            assert_eq!(PcmBuffer::from_s16le(bytes, 24_000, 1).samples, samples);
        }
    }

    #[rstest]
    #[case::stereo(2, 50)]
    #[case::mono(1, 100)]
    #[case::no_channels(0, 0)]
    fn frame_count_divides_interleaved_samples_by_channel_count(
        #[case] channels: u16,
        #[case] expected: usize,
    ) {
        assert_eq!(
            PcmBuffer::new(vec![0; 100], 44_100, channels).frame_count(),
            expected
        );
    }

    mod duration_ms {
        use super::*;

        #[rstest]
        #[case::stereo(88_200, 2)]
        #[case::mono(44_100, 1)]
        fn counts_frames_at_sample_rate(#[case] samples: usize, #[case] channels: u16) {
            assert_eq!(
                PcmBuffer::new(vec![0; samples], 44_100, channels).duration_ms(),
                1_000
            );
        }

        #[rstest]
        #[case::no_rate(0, 2)]
        #[case::no_channels(44_100, 0)]
        fn is_zero_without_frame_geometry(#[case] sample_rate: u32, #[case] channels: u16) {
            assert_eq!(
                PcmBuffer::new(vec![0; 100], sample_rate, channels).duration_ms(),
                0
            );
        }
    }

    #[test]
    fn apply_gain_saturates_at_i16_range_instead_of_wrapping() {
        let mut buf = PcmBuffer::new(vec![20_000, -20_000, 100], 8_000, 1);
        buf.apply_gain(2.0);
        assert_eq!(buf.samples, vec![i16::MAX, i16::MIN, 200]);
    }

    mod truncate_to_secs {
        use super::*;

        #[rstest]
        #[case::mono_under_length(1, 16_000, 1, 8_000)]
        #[case::mono_at_length(1, 16_000, 2, 16_000)]
        #[case::mono_over_length(1, 16_000, 3, 16_000)]
        #[case::mono_max_cap(1, 16_000, u32::MAX, 16_000)]
        #[case::stereo_under_length(2, 32_000, 1, 16_000)]
        #[case::stereo_at_length(2, 32_000, 2, 32_000)]
        #[case::stereo_over_length(2, 32_000, 3, 32_000)]
        #[case::stereo_max_cap(2, 32_000, u32::MAX, 32_000)]
        fn keeps_head_up_to_cap_counting_every_channel(
            #[case] channels: u16,
            #[case] initial: usize,
            #[case] cap: u32,
            #[case] expected: usize,
        ) {
            let mut buf = ramp(initial, 8_000, channels);
            buf.truncate_to_secs(cap);
            assert_eq!(buf.samples, ramp(expected, 8_000, channels).samples);
        }

        #[test]
        fn zero_cap_leaves_buffer_intact() {
            let mut buf = ramp(16_000, 8_000, 1);
            buf.truncate_to_secs(0);
            assert_eq!(buf.samples.len(), 16_000);
        }

        #[rstest]
        #[case::no_rate(0, 2)]
        #[case::no_channels(8_000, 0)]
        fn is_noop_without_frame_geometry(#[case] sample_rate: u32, #[case] channels: u16) {
            let mut buf = ramp(500, sample_rate, channels);
            buf.truncate_to_secs(1);
            assert_eq!(buf.samples.len(), 500);
        }
    }
}
