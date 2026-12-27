use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::error::AudioError;
use forge_speech_types::PcmBuffer;

const MILLIS_PER_SECOND: f32 = 1000.0;
const MAX_CLIP_DURATION_SECS: u64 = 10 * 60;
const BUDGET_SAMPLE_RATE_HZ: u64 = 96_000;
const BUDGET_CHANNELS: u64 = 2;
const MAX_DECODED_SAMPLES: u64 = MAX_CLIP_DURATION_SECS * BUDGET_SAMPLE_RATE_HZ * BUDGET_CHANNELS;

pub fn decode_file(path: &Path) -> Result<PcmBuffer, AudioError> {
    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    decode_stream(mss, hint)
}

pub fn decode_bytes(bytes: &[u8], hint_ext: Option<&str>) -> Result<PcmBuffer, AudioError> {
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mss = MediaSourceStream::new(Box::new(cursor), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }

    decode_stream(mss, hint)
}

pub fn probe_duration_secs(path: &Path) -> Result<f32, AudioError> {
    if let Some(secs) = light_probe_duration_secs(path)? {
        return Ok(secs);
    }
    let pcm = decode_file(path)?;
    Ok(pcm.duration_ms() as f32 / MILLIS_PER_SECOND)
}

fn light_probe_duration_secs(path: &Path) -> Result<Option<f32>, AudioError> {
    let file = std::fs::File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AudioError::Decode("no decodable audio track found".to_string()))?;

    Ok(match (track.time_base, track.duration) {
        (Some(time_base), Some(duration)) => time_base
            .calc_time(symphonia::core::units::Timestamp::new(
                i64::try_from(duration.get()).unwrap_or(i64::MAX),
            ))
            .map(|t| t.as_secs_f64() as f32),
        _ => None,
    })
}

fn decode_stream(mss: MediaSourceStream, hint: Hint) -> Result<PcmBuffer, AudioError> {
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AudioError::Decode("no decodable audio track found".to_string()))?;

    let track_id = track.id;
    let codec_params = track
        .codec_params
        .as_ref()
        .ok_or_else(|| AudioError::Decode("track has no codec parameters".to_string()))?
        .audio()
        .ok_or_else(|| AudioError::Decode("track is not audio".to_string()))?;

    let sample_rate = codec_params
        .sample_rate
        .ok_or_else(|| AudioError::Decode("track has no sample rate".to_string()))?;
    let channels = codec_params
        .channels
        .as_ref()
        .map(|c| u16::try_from(c.count()).unwrap_or(u16::MAX))
        .ok_or_else(|| AudioError::Decode("track has no channel info".to_string()))?;

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(codec_params, &AudioDecoderOptions::default())
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let max_samples = decoded_sample_limit(sample_rate, channels);
    let mut all_samples: Vec<i16> = Vec::new();
    let mut interleaved_buf: Vec<i16> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };

        if packet.track_id != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                interleaved_buf.clear();
                decoded.copy_to_vec_interleaved(&mut interleaved_buf);
                if interleaved_buf.len() > max_samples.saturating_sub(all_samples.len()) {
                    return Err(AudioError::ClipTooLong);
                }
                all_samples.extend_from_slice(&interleaved_buf);
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        }
    }

    Ok(PcmBuffer::new(all_samples, sample_rate, channels))
}

fn decoded_sample_limit(sample_rate: u32, channels: u16) -> usize {
    let by_duration = u64::from(sample_rate)
        .saturating_mul(u64::from(channels))
        .saturating_mul(MAX_CLIP_DURATION_SECS);
    usize::try_from(by_duration.min(MAX_DECODED_SAMPLES)).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::pcm::wave::encode_wave;

    const ONE_HZ: u32 = 1;
    const MONO: u16 = 1;
    const SAMPLES_AT_MAXIMUM_LENGTH: usize = MAX_CLIP_DURATION_SECS as usize;
    const RIFF_LEN_OFFSET: usize = 4;
    const DATA_LEN_OFFSET: usize = 40;
    const UNDECLARED_LEN: [u8; 4] = u32::MAX.to_le_bytes();
    const NOT_AUDIO: &[u8] = b"not a wav file at all";

    #[derive(Debug, Clone, Copy)]
    enum Entry {
        Bytes,
        File,
    }

    fn ramp(sample_rate: u32, channels: u16, duration_ms: u64) -> PcmBuffer {
        let frames = u64::from(sample_rate) * duration_ms / 1_000;
        let samples = (0..frames * u64::from(channels))
            .map(|index| (index % 2_048) as i16 - 1_024)
            .collect();
        PcmBuffer::new(samples, sample_rate, channels)
    }

    fn wave_file(bytes: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        file
    }

    fn decode_via(entry: Entry, wave: &[u8]) -> Result<PcmBuffer, AudioError> {
        match entry {
            Entry::Bytes => decode_bytes(wave, Some("wav")),
            Entry::File => decode_file(wave_file(wave).path()),
        }
    }

    fn one_hz_wave(samples: usize) -> Vec<u8> {
        encode_wave(&PcmBuffer::new(vec![0; samples], ONE_HZ, MONO))
    }

    fn streamed(mut wave: Vec<u8>) -> Vec<u8> {
        for offset in [RIFF_LEN_OFFSET, DATA_LEN_OFFSET] {
            wave[offset..offset + UNDECLARED_LEN.len()].copy_from_slice(&UNDECLARED_LEN);
        }
        wave
    }

    mod decode {
        use super::*;

        #[rstest]
        fn wave_keeps_rate_channels_and_length(
            #[values((22_050, 1, 100), (24_000, 1, 50), (44_100, 2, 500))] shape: (u32, u16, u64),
            #[values(Entry::Bytes, Entry::File)] entry: Entry,
        ) {
            let (sample_rate, channels, duration_ms) = shape;
            let source = ramp(sample_rate, channels, duration_ms);

            let decoded = decode_via(entry, &encode_wave(&source)).unwrap();

            assert_eq!(
                (decoded.sample_rate, decoded.channels, decoded.samples.len()),
                (sample_rate, channels, source.samples.len())
            );
        }

        #[test]
        fn pcm16_keeps_every_sample_exactly() {
            let samples = [
                i16::MIN,
                -1024,
                -2,
                -1,
                0,
                1,
                2,
                1024,
                16_384,
                i16::MAX - 1,
                i16::MAX,
            ];
            let wav_bytes = encode_wave(&PcmBuffer::new(samples.to_vec(), 24_000, 1));

            let pcm = decode_bytes(&wav_bytes, Some("wav")).unwrap();

            assert_eq!(pcm.samples, samples);
        }

        #[test]
        fn missing_file_is_io_error() {
            let dir = tempfile::tempdir().unwrap();
            let result = decode_file(&dir.path().join("audio.wav"));
            assert!(matches!(result, Err(AudioError::Io(_))), "got {result:?}");
        }

        #[test]
        fn non_audio_file_is_decode_error() {
            let file = wave_file(NOT_AUDIO);
            let result = decode_file(file.path());
            assert!(
                matches!(result, Err(AudioError::Decode(_))),
                "got {result:?}"
            );
        }

        #[test]
        fn clip_at_maximum_length_decodes_whole() {
            let pcm = decode_bytes(&one_hz_wave(SAMPLES_AT_MAXIMUM_LENGTH), Some("wav")).unwrap();

            assert_eq!(pcm.samples.len(), SAMPLES_AT_MAXIMUM_LENGTH);
        }

        #[rstest]
        #[case::bytes(Entry::Bytes)]
        #[case::file(Entry::File)]
        fn refuses_clip_one_sample_past_maximum_length(#[case] entry: Entry) {
            let result = decode_via(entry, &one_hz_wave(SAMPLES_AT_MAXIMUM_LENGTH + 1));

            assert!(
                matches!(result, Err(AudioError::ClipTooLong)),
                "got {result:?}"
            );
        }

        #[test]
        fn absurd_declared_rate_and_channels_are_held_to_fixed_sample_budget() {
            assert_eq!(
                decoded_sample_limit(u32::MAX, u16::MAX),
                usize::try_from(MAX_DECODED_SAMPLES).unwrap()
            );
        }
    }

    mod probe {
        use super::*;

        #[test]
        fn reports_wave_duration() {
            const EXPECTED_SECS: f32 = 0.5;
            const TOLERANCE_SECS: f32 = 0.01;
            let file = wave_file(&encode_wave(&ramp(22_050, 1, 500)));

            let secs = probe_duration_secs(file.path()).unwrap();

            assert!(
                (secs - EXPECTED_SECS).abs() < TOLERANCE_SECS,
                "probed {secs}s for a {EXPECTED_SECS}s clip"
            );
        }

        #[test]
        fn stream_without_declared_length_stops_at_maximum_length() {
            let file = wave_file(&streamed(one_hz_wave(SAMPLES_AT_MAXIMUM_LENGTH + 1)));

            let result = probe_duration_secs(file.path());

            assert!(
                matches!(result, Err(AudioError::ClipTooLong)),
                "got {result:?}"
            );
        }

        #[test]
        fn non_audio_file_is_decode_error() {
            let file = wave_file(NOT_AUDIO);

            assert!(matches!(
                probe_duration_secs(file.path()),
                Err(AudioError::Decode(_))
            ));
        }
    }
}
