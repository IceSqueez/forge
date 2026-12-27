#![cfg_attr(
    target_os = "macos",
    expect(unsafe_code, reason = "drives the AVSpeech synthesizer")
)]

#[cfg(target_os = "macos")]
use forge_speech_types::PcmBuffer;
#[cfg(target_os = "macos")]
use forge_tts_core::{ABANDON_POLL_INTERVAL, AbandonWatch, SynthesisRequest};

#[cfg(target_os = "macos")]
use crate::error::AvSpeechError;

#[cfg(target_os = "macos")]
pub(crate) fn new_synthesizer() -> objc2::rc::Retained<objc2_avf_audio::AVSpeechSynthesizer> {
    // SAFETY: the engine worker thread calls this and is the only thread that uses the synthesizer; it has no init preconditions.
    unsafe { objc2_avf_audio::AVSpeechSynthesizer::new() }
}

#[cfg(target_os = "macos")]
pub(crate) fn run_synthesis(
    synth: &objc2_avf_audio::AVSpeechSynthesizer,
    req: SynthesisRequest,
    watch: &AbandonWatch<'_>,
) -> Result<PcmBuffer, AvSpeechError> {
    use std::sync::{Arc, Condvar, Mutex};

    use core::ptr::NonNull;
    use objc2_avf_audio::{
        AVAudioBuffer, AVAudioPCMBuffer, AVSpeechBoundary, AVSpeechSynthesisVoice,
        AVSpeechUtterance,
    };
    use objc2_foundation::NSString;

    struct SynthState {
        samples: Vec<i16>,
        sample_rate: u32,
        channels: u32,
        done: bool,
    }

    let shared = Arc::new((
        Mutex::new(SynthState {
            samples: Vec::new(),
            sample_rate: crate::voices::AVSPEECH_SAMPLE_RATE_HZ,
            channels: 1,
            done: false,
        }),
        Condvar::new(),
    ));
    let shared_cb = Arc::clone(&shared);

    let block: block2::RcBlock<dyn Fn(NonNull<AVAudioBuffer>)> =
        block2::RcBlock::new(move |raw_buf: NonNull<AVAudioBuffer>| {
            objc2::rc::autoreleasepool(|_| {
                // SAFETY: writeUtterance:toBufferCallback: always delivers an AVAudioPCMBuffer, alive for this call.
                let pcm: &AVAudioPCMBuffer =
                    unsafe { &*(raw_buf.as_ptr() as *const AVAudioPCMBuffer) };

                // SAFETY: `pcm` is a live buffer and frameLength is a plain property read.
                let frame_count = unsafe { pcm.frameLength() } as usize;

                let (mutex, cvar) = &*shared_cb;
                let mut state = mutex.lock().unwrap_or_else(|e| e.into_inner());

                if frame_count == 0 {
                    state.done = true;
                    cvar.notify_one();
                    return;
                }

                // SAFETY: `pcm` is a live buffer and format is a plain property read.
                let fmt = unsafe { pcm.format() };
                // SAFETY: `fmt` is retained above and sampleRate is a plain property read.
                let sr = unsafe { fmt.sampleRate() };
                // SAFETY: `fmt` is retained above and channelCount is a plain property read.
                let ch = unsafe { fmt.channelCount() };
                state.sample_rate = sr as u32;
                state.channels = ch;

                let channel_count = ch as usize;
                // SAFETY: `pcm` is a live buffer; a null result for a non-float format is checked below.
                let float_channels = unsafe { pcm.floatChannelData() };
                if !float_channels.is_null() {
                    let planes: Vec<&[f32]> = (0..channel_count)
                        .map(|channel| {
                            // SAFETY: `channel` is below channelCount, and each plane holds frameLength samples of this live buffer.
                            unsafe {
                                std::slice::from_raw_parts(
                                    (*float_channels.add(channel)).as_ptr(),
                                    frame_count,
                                )
                            }
                        })
                        .collect();
                    append_float_frames(&planes, &mut state.samples);
                    return;
                }
                // SAFETY: `pcm` is a live buffer; a null result for a non-int16 format is checked below.
                let int_channels = unsafe { pcm.int16ChannelData() };
                if int_channels.is_null() {
                    state.done = true;
                    cvar.notify_one();
                    return;
                }
                let planes: Vec<&[i16]> = (0..channel_count)
                    .map(|channel| {
                        // SAFETY: `channel` is below channelCount, and each plane holds frameLength samples of this live buffer.
                        unsafe {
                            std::slice::from_raw_parts(
                                (*int_channels.add(channel)).as_ptr(),
                                frame_count,
                            )
                        }
                    })
                    .collect();
                append_int16_frames(&planes, &mut state.samples);
            });
        });

    let prepared: Result<(), AvSpeechError> = objc2::rc::autoreleasepool(|_| {
        let ns_text = NSString::from_str(&req.text);
        // SAFETY: `ns_text` is a valid NSString alive across the call.
        let utterance = unsafe { AVSpeechUtterance::speechUtteranceWithString(&ns_text) };

        let ns_voice_id = NSString::from_str(&req.voice_id.0);
        // SAFETY: `ns_voice_id` is a valid NSString alive across the call.
        let voice_opt = unsafe { AVSpeechSynthesisVoice::voiceWithIdentifier(&ns_voice_id) };
        let Some(voice) = voice_opt else {
            return Err(AvSpeechError::InvalidVoice(req.voice_id.clone()));
        };
        // SAFETY: voice is a valid Retained value alive within this autoreleasepool.
        unsafe { utterance.setVoice(Some(&voice)) };

        let apple_rate = crate::synth::rate_apple_from_multiplier(req.rate_multiplier);
        let pitch_mult = crate::synth::pitch_mult_from_semitones(req.pitch_semitones);
        // SAFETY: plain float property setter on the utterance owned by this closure.
        unsafe { utterance.setRate(apple_rate) };
        // SAFETY: plain float property setter on the utterance owned by this closure.
        unsafe { utterance.setPitchMultiplier(pitch_mult) };

        // SAFETY: the synthesizer copies the block on write, and `block` stays alive until this function waits out completion.
        unsafe {
            synth.writeUtterance_toBufferCallback(&utterance, block2::RcBlock::as_ptr(&block));
        }
        Ok(())
    });
    prepared?;

    let (mutex, cvar) = &*shared;
    let mut final_state = mutex.lock().unwrap_or_else(|e| e.into_inner());
    while !final_state.done {
        if watch.is_abandoned() {
            drop(final_state);
            // SAFETY: plain message send on the synthesizer owned by this worker thread.
            unsafe { synth.stopSpeakingAtBoundary(AVSpeechBoundary::Immediate) };
            return Err(AvSpeechError::Timeout);
        }
        final_state = cvar
            .wait_timeout_while(final_state, ABANDON_POLL_INTERVAL, |s| !s.done)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }

    if final_state.samples.is_empty() {
        return Err(AvSpeechError::NoAudio);
    }

    Ok(PcmBuffer::new(
        std::mem::take(&mut final_state.samples),
        final_state.sample_rate,
        final_state.channels as u16,
    ))
}

#[cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "used only by the macos synthesis backend")
)]
fn append_float_frames(planes: &[&[f32]], out: &mut Vec<i16>) {
    append_interleaved(planes, out, |sample| {
        (sample * i16::MAX as f32).clamp(i16::MIN as f32, i16::MAX as f32) as i16
    });
}

#[cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "used only by the macos synthesis backend")
)]
fn append_int16_frames(planes: &[&[i16]], out: &mut Vec<i16>) {
    append_interleaved(planes, out, |sample| sample);
}

#[cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "used only by the macos synthesis backend")
)]
fn append_interleaved<T: Copy>(planes: &[&[T]], out: &mut Vec<i16>, convert: impl Fn(T) -> i16) {
    let frame_count = planes.first().map_or(0, |plane| plane.len());
    for frame in 0..frame_count {
        out.extend(
            planes
                .iter()
                .filter_map(|plane| plane.get(frame).copied())
                .map(&convert),
        );
    }
}

#[cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "used only by the macos synthesis backend")
)]
pub(crate) fn rate_apple_from_multiplier(multiplier: f32) -> f32 {
    const RATE_DEFAULT: f32 = 0.5;
    const RATE_MAX: f32 = 1.0;
    const RATE_MIN: f32 = 0.0;
    (RATE_DEFAULT + (multiplier - 1.0) * (RATE_MAX - RATE_DEFAULT)).clamp(RATE_MIN, RATE_MAX)
}

#[cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "used only by the macos synthesis backend")
)]
pub(crate) fn pitch_mult_from_semitones(semitones: f32) -> f32 {
    forge_tts_core::pitch_ratio_from_semitones(semitones).clamp(0.5, 2.0)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn assert_close(got: f32, expected: f32) {
        assert!(
            (got - expected).abs() < 1e-6,
            "expected {expected}, got {got}"
        );
    }

    mod float_frames {
        use super::*;

        fn converted(planes: &[&[f32]]) -> Vec<i16> {
            let mut out = Vec::new();
            append_float_frames(planes, &mut out);
            out
        }

        #[rstest]
        #[case::no_planes(Vec::new())]
        #[case::empty_plane(vec![&[][..]])]
        fn appends_nothing_without_frames(#[case] planes: Vec<&[f32]>) {
            assert!(converted(&planes).is_empty());
        }

        #[test]
        fn scales_unit_range_to_full_sample_range() {
            assert_eq!(converted(&[&[0.0, 1.0, -1.0]]), [0, i16::MAX, -i16::MAX]);
        }

        #[test]
        fn clamps_samples_beyond_unit_range() {
            assert_eq!(converted(&[&[2.0, -2.0]]), [i16::MAX, i16::MIN]);
        }

        #[test]
        fn interleaves_planes_frame_by_frame() {
            assert_eq!(
                converted(&[&[0.0, 1.0], &[-1.0, 0.5]]),
                [0, -i16::MAX, i16::MAX, 16383]
            );
        }
    }

    mod int16_frames {
        use super::*;

        #[rstest]
        #[case::empty_plane(vec![&[][..]], Vec::new())]
        #[case::mono(vec![&[1, -2, 3][..]], vec![1, -2, 3])]
        #[case::stereo(vec![&[1, 2][..], &[-1, -2][..]], vec![1, -1, 2, -2])]
        fn interleaves_samples_unchanged(#[case] planes: Vec<&[i16]>, #[case] expected: Vec<i16>) {
            let mut out = Vec::new();
            append_int16_frames(&planes, &mut out);
            assert_eq!(out, expected);
        }
    }

    mod rate {
        use super::*;

        #[rstest]
        #[case::neutral(1.0, 0.5)]
        #[case::quarter(0.25, 0.125)]
        #[case::half(0.5, 0.25)]
        #[case::double(2.0, 1.0)]
        fn scales_multiplier_around_apple_default(#[case] multiplier: f32, #[case] expected: f32) {
            assert_close(rate_apple_from_multiplier(multiplier), expected);
        }

        #[test]
        fn clamps_at_maximum_beyond_double_speed() {
            assert_close(rate_apple_from_multiplier(4.0), 1.0);
        }
    }

    mod pitch {
        use super::*;

        #[rstest]
        #[case::neutral(0.0, 1.0)]
        #[case::half_octave_up(6.0, 2.0_f32.powf(0.5))]
        #[case::half_octave_down(-6.0, 2.0_f32.powf(-0.5))]
        #[case::octave_up(12.0, 2.0)]
        #[case::octave_down(-12.0, 0.5)]
        fn converts_semitones_to_multiplier(#[case] semitones: f32, #[case] expected: f32) {
            assert_close(pitch_mult_from_semitones(semitones), expected);
        }

        #[rstest]
        #[case::two_octaves_up(24.0, 2.0)]
        #[case::two_octaves_down(-24.0, 0.5)]
        fn clamps_at_octave_extremes(#[case] semitones: f32, #[case] expected: f32) {
            assert_close(pitch_mult_from_semitones(semitones), expected);
        }
    }
}
