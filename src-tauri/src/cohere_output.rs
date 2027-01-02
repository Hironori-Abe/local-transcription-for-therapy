use serde_json::{json, Value};

struct Word {
    key: String,
    start: f64,
    end: f64,
}

fn is_alignment_char(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c,
            '。' | '、' | '.' | ',' | '!' | '?' | '！' | '？' | '…' | '，' | '；' | '：'
        )
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['。', '.', '!', '?', '！', '？'])
}

pub(super) fn convert(
    raw: &Value,
    language: &str,
    device: &str,
) -> Result<(Vec<Value>, String), String> {
    let invalid = || "Cohere の出力形式が不正です。".to_string();
    if raw["version"].as_u64() != Some(1)
        || raw["language"].as_str() != Some(language)
        || raw["device"].as_str() != Some(device)
    {
        return Err(invalid());
    }
    let text = raw["text"].as_str().ok_or_else(invalid)?;
    let duration = raw["durationMs"].as_u64().ok_or_else(invalid)?;
    let items = raw["words"].as_array().ok_or_else(invalid)?;
    if text.is_empty() {
        return if items.is_empty() {
            Ok((vec![], String::new()))
        } else {
            Err(invalid())
        };
    }
    let words: Vec<Word> = items
        .iter()
        .filter_map(|word| {
            let start = word["startMs"].as_u64()?;
            let end = word["endMs"].as_u64()?;
            let key: String = word["text"]
                .as_str()?
                .chars()
                .filter(|c| is_alignment_char(*c))
                .collect();
            // Allow a model frame of rounding error at the end of the recording.
            (!key.is_empty() && end >= start && end <= duration.saturating_add(80)).then_some(
                Word {
                    key,
                    start: start.min(duration) as f64 / 1000.0,
                    end: end.min(duration) as f64 / 1000.0,
                },
            )
        })
        .collect();

    let mut compact = String::new();
    let mut offsets = Vec::new();
    for (index, c) in text.char_indices().filter(|(_, c)| is_alignment_char(*c)) {
        compact.push(c);
        offsets.extend(index..index + c.len_utf8());
    }
    let mut left = 0;
    let forward: Vec<_> = words
        .iter()
        .map(|word| {
            let at = left + compact[left..].find(&word.key)?;
            left = at + word.key.len();
            Some(at)
        })
        .collect();
    let mut right = compact.len();
    let mut anchors = Vec::new();
    for (word, forward_at) in words.iter().zip(forward).rev() {
        if let Some(at) = compact[..right].rfind(&word.key) {
            right = at;
            if Some(at) == forward_at {
                anchors.push((offsets[at], word));
            }
        }
    }
    anchors.reverse();
    let mut last_start = 0.0;
    anchors.retain(|(_, word)| {
        if word.start < last_start {
            return false;
        }
        last_start = word.start;
        true
    });
    if anchors.is_empty() {
        return Ok((
            vec![json!({"id":0,"text":text,"start":0,"end":duration as f64 / 1000.0})],
            text.into(),
        ));
    }

    // Keep every byte of the authoritative text. Unmatched spans remain between
    // their surrounding anchors without assigning an invented word timestamp.
    let mut rows = Vec::new();
    let mut row_words = Vec::new();
    let mut row_start = 0;
    let mut piece_start = 0;
    let mut row_time = anchors[0].1.start;
    for (index, (_, word)) in anchors.iter().enumerate() {
        let next = anchors.get(index + 1);
        let piece_end = next.map_or(text.len(), |(at, _)| {
            let gap = &text[piece_start..*at];
            piece_start + gap.trim_end_matches(char::is_whitespace).len()
        });
        let piece = &text[piece_start..piece_end];
        row_words.push(json!({"word":piece,"start":word.start,"end":word.end}));
        if next
            .is_none_or(|(_, following)| following.start - word.end > 1.0 || ends_sentence(piece))
        {
            rows.push(json!({
                "id": rows.len(), "text": &text[row_start..piece_end],
                "start": row_time, "end": word.end.max(row_time),
                "words": std::mem::take(&mut row_words), "cohereAligned": true,
                "cohereLanguage": language
            }));
            row_start = piece_end;
            row_time = next.map_or(word.end, |(_, following)| following.start);
        }
        piece_start = piece_end;
    }
    Ok((rows, text.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_text_missing_from_word_timestamps() {
        let text = "あの、今日は。 Hello, omitted world!";
        let raw = json!({
            "version":1,"device":"cpu","language":"ja","durationMs":4000,"text":text,
            "words":[{"text":"今日","startMs":400,"endMs":600},{"text":"Hello","startMs":1200,"endMs":1400},{"text":"world","startMs":1700,"endMs":1900}]
        });
        let (rows, full) = convert(&raw, "ja", "cpu").unwrap();
        assert_eq!(full, text);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .map(|row| row["text"].as_str().unwrap())
                .collect::<String>(),
            text
        );
        assert!(convert(&raw, "ja", "vulkan").is_err());
    }

    #[test]
    #[ignore = "requires local Cohere and Nemotron JSON from the same demo audio"]
    fn demo_preserves_all_text_and_assigns_speakers() {
        use crate::ggml_speech::{
            parse_nemo_diarization, postprocess_diarization, split_segments_by_speaker,
        };
        let load = |name: &str| {
            let path = std::env::var_os(name).expect("local JSON fixture path");
            serde_json::from_slice::<Value>(&std::fs::read(path).expect("read fixture"))
                .expect("valid JSON fixture")
        };
        let native = load("LOTT_TEST_COHERE_JSON");
        let nemo = load("LOTT_TEST_NEMOTRON_JSON");
        let device = native["device"].as_str().unwrap();
        let language = native["language"].as_str().unwrap();
        let (segments, text) = convert(&native, language, device).unwrap();
        let turns = parse_nemo_diarization(&nemo).unwrap();
        let (diarization, _) = postprocess_diarization(&turns, 2);
        let assigned = split_segments_by_speaker(&segments, &diarization).unwrap();
        assert_eq!(
            assigned
                .iter()
                .map(|row| row["text"].as_str().unwrap())
                .collect::<String>(),
            text
        );
        let assigned_count = assigned
            .iter()
            .filter(|row| row["speaker"].is_string())
            .count();
        assert_eq!(assigned_count, assigned.len());
        assert!(segments.len() > 1, "the conversation must retain multiple timed rows");
        assert!(assigned.iter().any(|row| row["speaker"] != assigned[0]["speaker"]));
        eprintln!(
            "ASR rows: {}, speaker rows: {assigned_count}, source characters: {}",
            segments.len(),
            text.chars().count()
        );
    }
}
