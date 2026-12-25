//! Local estimates for the original take. No samples leave this module.
use super::recording::voice;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const FRAME_MS: u32 = 20;
const BYTES_PER_MS: usize = 32; // mono PCM16, 16 kHz
const MIN_PAUSE_MS: u32 = 500;
const INVALID: &str = "Не удалось прочитать запись ответа. / Could not read the answer recording.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Metrics {
    pub(super) duration_ms: u32,
    pub(super) words: u32,
    pub(super) words_per_minute: Option<u32>,
    pub(super) pause_count: u32,
    pub(super) pause_ms: u32,
    pub(super) longest_pauses: Vec<Pause>,
    pub(super) fillers: Vec<Filler>,
    pub(super) reliable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pause {
    pub(super) start_ms: u32,
    pub(super) duration_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Filler {
    pub(super) phrase: String,
    pub(super) count: u32,
}

// These are candidates, not judgements about the speaker's intent. Match whole
// words, prefer the longest phrase and don't join words across punctuation.
fn transcript_stats(text: &str) -> (u32, Vec<Filler>) {
    let text = text.to_lowercase();
    let mut counts = BTreeMap::new();
    let mut words = 0;
    for part in text.split(|c: char| {
        !(c.is_alphanumeric() || c.is_whitespace() || matches!(c, '-' | '‑' | '\'' | '’'))
    }) {
        let mut tokens = part
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|word| !word.is_empty())
            .peekable();
        while let Some(word) = tokens.next() {
            words += 1;
            let pair = match (word, tokens.peek().copied()) {
                ("ну", Some("вот")) => "ну вот",
                ("как", Some("бы")) => "как бы",
                ("так", Some("сказать")) => "так сказать",
                ("в", Some("общем")) => "в общем",
                ("это", Some("самое")) => "это самое",
                ("you", Some("know")) => "you know",
                ("i", Some("mean")) => "i mean",
                _ => "",
            };
            if !pair.is_empty() {
                tokens.next();
                words += 1;
                *counts.entry(pair).or_insert(0) += 1;
            } else if matches!(
                word,
                "ну" | "короче"
                    | "типа"
                    | "э"
                    | "ээ"
                    | "эээ"
                    | "э-э"
                    | "э-э-э"
                    | "эм"
                    | "эмм"
                    | "м-м"
                    | "ммм"
                    | "um"
                    | "umm"
                    | "uh"
                    | "uhh"
                    | "erm"
                    | "hmm"
            ) {
                *counts.entry(word).or_insert(0) += 1;
            }
        }
    }
    let mut fillers: Vec<_> = counts
        .into_iter()
        .map(|(phrase, count)| Filler {
            phrase: phrase.into(),
            count,
        })
        .collect();
    fillers.sort_by_key(|entry| std::cmp::Reverse(entry.count));
    (words, fillers)
}

// Mean square after removing the frame's DC offset. Use i64 for the sum of
// squares so a clipped microphone cannot overflow the accumulator.
fn power(frame: &[u8]) -> u64 {
    let n = (frame.len() / 2) as i64;
    let mut sum = 0;
    let mut squares = 0;
    for sample in frame.as_chunks::<2>().0 {
        let x = i64::from(i16::from_le_bytes(*sample));
        sum += x;
        squares += x * x;
    }
    ((squares * n - sum * sum) / (n * n)) as u64
}

pub(super) fn measure(wav: &[u8], transcript: &str) -> Result<Metrics, String> {
    let pcm = wav.get(44..).ok_or(INVALID)?;
    if pcm.is_empty()
        || pcm.len() > BYTES_PER_MS * 600_000
        || !pcm.len().is_multiple_of(2)
        || wav[..44] != voice::header(pcm.len())
    {
        return Err(INVALID.into());
    }
    let (words, fillers) = transcript_stats(transcript);
    let mut result = Metrics {
        duration_ms: pcm.len().div_ceil(BYTES_PER_MS) as u32,
        words,
        words_per_minute: None,
        pause_count: 0,
        pause_ms: 0,
        longest_pauses: Vec::new(),
        fillers,
        reliable: false,
    };
    if words < 3 || result.duration_ms < 3_000 {
        return Ok(result);
    }

    let energies: Vec<_> = pcm
        .as_chunks::<{ FRAME_MS as usize * BYTES_PER_MS }>()
        .0
        .iter()
        .map(|frame| power(frame))
        .collect();
    let mut levels = energies.clone();
    levels.sort_unstable();
    // Estimate background from the quietest frames. Cap the rank at 200 ms
    // so even a single short gap in a long take can establish the noise floor.
    let quiet = levels[(levels.len() / 10).min(10)];
    let loud = levels[levels.len() * 95 / 100];
    if loud < 32 * 32 || loud < quiet * 9 {
        return Ok(result);
    }
    // Above the noise floor by 6 dB, at most 20 dB below typical loud speech.
    let threshold = (quiet * 4).max(loud / 100);
    let mut first = None;
    let mut end = 0;
    let mut active_ms = 0;
    let mut pauses = Vec::new();
    let mut i = 0;
    while i < energies.len() {
        if energies[i] < threshold {
            i += 1;
            continue;
        }
        let start = i;
        while i < energies.len() && energies[i] >= threshold {
            i += 1;
        }
        // Isolated clicks shorter than 60 ms shouldn't split a silence.
        if i - start < 3 {
            continue;
        }
        let start_ms = start as u32 * FRAME_MS;
        if first.is_some() && start_ms - end >= MIN_PAUSE_MS {
            pauses.push(Pause {
                start_ms: end,
                duration_ms: start_ms - end,
            });
        }
        first.get_or_insert(start_ms);
        end = i as u32 * FRAME_MS;
        active_ms += end - start_ms;
    }

    let span = end - first.unwrap_or(0);
    if span >= 3_000 && active_ms >= 1_000 {
        result.reliable = true;
        result.words_per_minute =
            Some((f64::from(words) * 60_000. / f64::from(span)).round() as u32);
        result.pause_count = pauses.len() as u32;
        result.pause_ms = pauses.iter().map(|p| p.duration_ms).sum();
        pauses.sort_by_key(|p| std::cmp::Reverse(p.duration_ms));
        pauses.truncate(5);
        result.longest_pauses = pauses;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Я улучшил время ответа сервиса в два раза";

    // Each test segment specifies duration in milliseconds and peak amplitude.
    fn wave(segments: &[(usize, i16)]) -> Vec<u8> {
        let bytes = segments.iter().map(|(ms, _)| ms).sum::<usize>() * BYTES_PER_MS;
        let mut wav = voice::header(bytes).to_vec();
        for &(ms, amplitude) in segments {
            for _ in 0..ms * 8 {
                wav.extend(amplitude.to_le_bytes());
                wav.extend((-amplitude).to_le_bytes());
            }
        }
        wav
    }

    #[test]
    fn pace_excludes_padding_and_pause_offsets_use_recording_time() {
        let wav = wave(&[
            (1500, 500),
            (2000, 3000),
            (400, 500),
            (40, 30000),
            (560, 500),
            (2000, 3000),
            (1000, 500),
        ]);
        let m = measure(&wav, ANSWER).unwrap();
        assert!(m.reliable);
        assert_eq!(m.duration_ms, 7500);
        assert_eq!(m.words, 8);
        assert_eq!(m.words_per_minute, Some(96));
        assert_eq!(m.pause_ms, 1000);
        assert_eq!(m.pause_count, 1);
        assert_eq!(
            m.longest_pauses,
            [Pause {
                start_ms: 3500,
                duration_ms: 1000
            }]
        );
        let json = serde_json::to_value(m).unwrap();
        assert_eq!(json["wordsPerMinute"], 96);
        assert_eq!(json["longestPauses"][0]["startMs"], 3500);
    }

    #[test]
    fn only_half_second_gaps_count_and_only_five_are_listed() {
        let mut segments = vec![(500, 3000)];
        for duration in [480, 500, 600, 700, 800, 900, 1000] {
            segments.extend([(duration, 0), (500, 3000)]);
        }
        let m = measure(&wave(&segments), ANSWER).unwrap();
        assert!(m.reliable);
        assert_eq!(m.pause_count, 6);
        assert_eq!(m.pause_ms, 4500);
        assert_eq!(
            m.longest_pauses
                .iter()
                .map(|p| p.duration_ms)
                .collect::<Vec<_>>(),
            [1000, 900, 800, 700, 600]
        );
    }

    #[test]
    fn silence_flat_noise_short_and_sparse_clips_have_no_estimated_pace() {
        for wav in [
            wave(&[(5000, 0)]),
            wave(&[(5000, 500)]),
            wave(&[(1000, 5000), (500, 0), (1000, 5000)]),
            wave(&[(400, 5000), (4000, 0), (400, 5000)]),
            wave(&[(2000, 0), (1500, 5000), (2000, 0)]),
        ] {
            let m = measure(&wav, ANSWER).unwrap();
            assert!(!m.reliable);
            assert_eq!(m.words_per_minute, None);
            assert!(m.longest_pauses.is_empty());
            assert_eq!(m.words, 8);
        }
        let wav = wave(&[(2000, 3000), (1000, 0), (2000, 3000)]);
        assert_eq!(measure(&wav, "ну").unwrap().words_per_minute, None);
    }

    #[test]
    fn matches_whole_nonoverlapping_filler_candidates_in_both_languages() {
        let (words, fillers) = transcript_stats(
            "Ну вот! ну, НУ! минуту, это не типаж. Как бы, КАК БЫ. Так. сказать. You know, I mean. Um, umbrella, UH. We're full-stack. Э-э.",
        );
        assert_eq!(words, 24);
        let counts = fillers
            .iter()
            .map(|f| (f.phrase.as_str(), f.count))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            counts,
            BTreeMap::from([
                ("ну вот", 1),
                ("ну", 2),
                ("как бы", 2),
                ("э-э", 1),
                ("you know", 1),
                ("i mean", 1),
                ("um", 1),
                ("uh", 1),
            ])
        );
    }

    #[test]
    fn rejects_missing_audio_and_mismatched_wav_headers() {
        assert!(measure(&[], ANSWER).is_err());
        assert!(measure(&wave(&[]), ANSWER).is_err());
        let mut wav = wave(&[(500, 1000)]);
        wav[24] = 0;
        assert!(measure(&wav, ANSWER).is_err());
    }
}
