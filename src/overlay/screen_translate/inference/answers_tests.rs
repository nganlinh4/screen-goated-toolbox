//! Plays whole chains of scripted answers: good ones in every shape that models use, answers
//! cut anywhere, refusals, and answers that are wrong in ways seen from weak models.

use super::*;
use crate::overlay::screen_translate::inference::tests::candidate;

/// Texts with everything that could be mistaken for the structure around them.
const TEXTS: [&str; 3] = [
    r#"Mở "tệp" {0}, rồi [Lưu]: }"#,
    r#"C:\tạm\"translations": {"1":"x"} 🙂"#,
    "Dòng một\nDòng hai",
];

enum Reply {
    /// Translates whatever it is asked for.
    Good,
    /// Sends this text and ends normally.
    Whole(String),
    /// Sends this text and then loses the connection.
    Cut(String),
}

struct Played {
    shown: Vec<(u16, String)>,
    asked: Vec<Vec<u16>>,
    outcome: TranslationOutcome,
}

impl Played {
    fn texts(&self) -> Vec<(u16, String)> {
        let text = |region: &TranslationRegion| (region.id, region.translated_segments.join(" "));
        self.outcome.document.regions.iter().map(text).collect()
    }
}

fn units() -> Vec<DetectedTextRegion> {
    vec![candidate(11, 20), candidate(12, 40), candidate(13, 60)]
}

fn expected(id: u16) -> &'static str {
    TEXTS[usize::from(id - 11)]
}

fn all_expected() -> Vec<(u16, String)> {
    (11..=13).map(|id| (id, expected(id).to_owned())).collect()
}

fn keyed(texts: &[&str]) -> String {
    let members = texts
        .iter()
        .enumerate()
        .map(|(slot, text)| format!("\"{slot}\":{}", serde_json::json!(text)))
        .collect::<Vec<_>>();
    format!("{{\"translations\":{{{}}}}}", members.join(","))
}

fn listed(texts: &[&str]) -> String {
    let members = texts.iter().enumerate();
    let members =
        members.map(|(slot, text)| serde_json::json!({"slot": slot, "translation": text}));
    serde_json::json!({ "translations": members.collect::<Vec<_>>() }).to_string()
}

/// Runs a chain the way the model loop does, with answers arriving in pieces of a given size.
fn play(units: &[DetectedTextRegion], script: &[Reply], piece: usize) -> Played {
    let mut answers = Answers::new(units);
    let mut shown = Vec::new();
    let mut asked = Vec::new();
    let mut show = |region: TranslationRegion| {
        shown.push((region.id, region.translated_segments.join(" ")));
    };
    let mut ended = None;
    for (index, reply) in script.iter().enumerate() {
        let pending = answers.pending();
        asked.push(pending.iter().map(|unit| unit.id).collect());
        let mut attempt = answers.begin(&pending, || index + 1 < script.len());
        let (text, transport) = match reply {
            Reply::Good => {
                let texts = pending.iter().map(|unit| expected(unit.id));
                let text = keyed(&texts.collect::<Vec<_>>());
                (text.clone(), Ok(text))
            }
            Reply::Whole(text) => (text.clone(), Ok(text.clone())),
            Reply::Cut(text) => (text.clone(), Err(anyhow::anyhow!("connection lost"))),
        };
        let characters = text.chars().collect::<Vec<_>>();
        for chunk in characters.chunks(piece) {
            answers.receive(&mut attempt, &chunk.iter().collect::<String>(), &mut show);
        }
        ended = match answers.finish(&mut attempt, transport, &mut show) {
            Verdict::Complete(document) => Some(document.into()),
            Verdict::Incomplete { .. } => answers.settle_review(&attempt, &mut show),
        };
        if ended.is_some() {
            break;
        }
    }
    let outcome = ended.unwrap_or_else(|| answers.give_up(&mut show));
    Played {
        shown,
        asked,
        outcome,
    }
}

/// Nothing half-finished, nothing on another unit, and nothing shown twice.
fn assert_only_right_texts(played: &Played, what: &str) {
    let mut seen = HashSet::new();
    for (id, text) in &played.shown {
        assert_eq!(text, expected(*id), "{what}");
        assert!(seen.insert(*id), "unit {id} was shown twice: {what}");
    }
}

fn good_shapes() -> Vec<String> {
    let plain = keyed(&TEXTS);
    let list = listed(&TEXTS);
    let wrapper = "{\"translations\":";
    let bare = &plain[wrapper.len()..plain.len() - 1];
    let bare_list = &list[wrapper.len()..list.len() - 1];
    vec![
        plain.clone(),
        list.clone(),
        bare.to_owned(),
        bare_list.to_owned(),
        format!("```json\n{plain}\n```"),
        format!("```\n{bare}\n```"),
        format!("```json\n{bare_list}\n```"),
        format!("Here is the translation you asked for:\n\n{plain}\n\nAnything else?"),
        format!("<think>The \"translations\" object needs three keys.</think>\n{plain}"),
        format!("<think>Maybe {{\"translations\":{{\"0\":\"...\"}}}}?</think>{plain}"),
        format!(
            "{:#}",
            serde_json::from_str::<serde_json::Value>(&plain).unwrap()
        ),
        plain.replace("\\n", "\n"),
        plain.replace("}}", ",}}"),
    ]
}

#[test]
fn every_usual_shape_of_a_good_answer_is_understood() {
    for answer in good_shapes() {
        for piece in [1, 7, usize::MAX] {
            let played = play(&units(), &[Reply::Whole(answer.clone())], piece);
            assert_only_right_texts(&played, &answer);
            assert_eq!(played.texts(), all_expected(), "{answer}");
            assert!(played.outcome.unresolved.is_empty(), "{answer}");
        }
    }
}

#[test]
fn an_answer_cut_anywhere_shows_whole_texts_and_the_next_model_adds_the_rest() {
    for answer in good_shapes() {
        for (end, _) in answer.char_indices() {
            let cut = answer[..end].to_owned();
            for first in [Reply::Cut(cut.clone()), Reply::Whole(cut.clone())] {
                let played = play(&units(), &[first, Reply::Good], usize::MAX);
                assert_only_right_texts(&played, &cut);
                assert_eq!(played.texts(), all_expected(), "{cut}");
                let missing = played.asked.get(1).map_or(0, Vec::len);
                assert_eq!(played.shown.len(), 3, "{cut}");
                assert!(missing <= 3, "{cut}");
            }
        }
    }
}

#[test]
fn a_lost_or_doubled_mark_never_moves_a_text_to_another_unit() {
    let answer = keyed(&TEXTS);
    let mut in_text = false;
    let mut escaped = false;
    for (at, mark) in answer.char_indices() {
        if mark == '"' && !escaped {
            in_text = !in_text;
        }
        escaped = in_text && mark == '\\' && !escaped;
        if in_text || mark == '"' {
            continue;
        }
        let (before, after) = (&answer[..at], &answer[at + 1..]);
        for broken in [
            format!("{before}{after}"),
            format!("{before}{mark}{mark}{after}"),
        ] {
            let played = play(&units(), &[Reply::Whole(broken.clone()), Reply::Good], 5);
            assert_only_right_texts(&played, &broken);
            assert_eq!(played.texts(), all_expected(), "{broken}");
        }
    }
}

#[test]
fn a_useless_answer_shows_nothing_wrong_and_leaves_the_work_to_the_next_model() {
    let [first, second, third] = TEXTS.map(|text| serde_json::json!(text).to_string());
    let useless = [
        // Counts from one, which would move every text to the unit below it.
        format!(r#"{{"translations":{{"1":{first},"2":{second},"3":{third}}}}}"#),
        format!(
            r#"{{"translations":[{{"slot":1,"translation":{first}}},{{"slot":2,"translation":{second}}},{{"slot":3,"translation":{third}}}]}}"#
        ),
        format!(r#"{{"1":{first},"2":{second},"3":{third}}}"#),
        // Uses the numbers of the units instead of the slots.
        format!(r#"{{"translations":{{"11":{first},"12":{second},"13":{third}}}}}"#),
        // Uses the source texts as keys, or leaves the keys out.
        format!(r#"{{"translations":{{"source-11":{first},"source-12":{second}}}}}"#),
        format!(r#"{{"translations":[{first},{second}]}}"#),
        r#"{"translations":{"0":"","1":"   ","2":null}}"#.into(),
        r#"{"translations":{"0":1,"1":true,"2":["a"]}}"#.into(),
        r#"{"translations":{}}"#.into(),
        r#"{"translations":null}"#.into(),
        r#"{"error":{"code":429,"message":"Too many requests"}}"#.into(),
        "I'm sorry, but I can't help with that.".into(),
        "<html><body>502 Bad Gateway</body></html>".into(),
        "<think>The \"translations\" are".into(),
        "{".repeat(5000),
        String::new(),
    ];
    for answer in useless {
        for piece in [1, usize::MAX] {
            let alone = play(&units(), &[Reply::Whole(answer.clone())], piece);
            assert!(alone.shown.is_empty(), "{answer}: {:?}", alone.shown);
            assert_eq!(alone.outcome.unresolved, [11, 12, 13], "{answer}");
            assert!(alone.outcome.warning().is_some());
            let script = [Reply::Whole(answer.clone()), Reply::Good];
            let rescued = play(&units(), &script, piece);
            assert_eq!(rescued.texts(), all_expected(), "{answer}");
        }
    }
}

#[test]
fn a_partial_answer_keeps_its_slots_and_the_next_model_gets_new_ones() {
    let [first, _, third] = TEXTS.map(|text| serde_json::json!(text).to_string());
    let gap = format!(r#"{{"translations":{{"2":{third},"0":{first},"2":"again","7":"none"}}}}"#);
    let played = play(&units(), &[Reply::Whole(gap), Reply::Good], 3);
    assert_only_right_texts(&played, "a gap in the middle");
    assert_eq!(played.asked, [vec![11, 12, 13], vec![12]]);
    assert_eq!(played.texts(), all_expected());
    let without_first = format!(r#"{{"translations":{{"2":{third}}}}}"#);
    let played = play(&units(), &[Reply::Whole(without_first), Reply::Good], 3);
    // Without slot 0 nobody can tell where the count started, so all of it is asked again.
    assert_eq!(played.asked, [vec![11, 12, 13], vec![11, 12, 13]]);
    assert_eq!(played.texts(), all_expected());
}

#[test]
fn a_chain_without_any_useful_model_keeps_what_it_got_and_names_the_rest() {
    let first = keyed(&TEXTS[..1]);
    let script = [
        Reply::Cut(String::new()),
        Reply::Whole(first),
        Reply::Cut(r#"{"translations":{"0":"ha"#.into()),
    ];
    let played = play(&units(), &script, 4);
    assert_eq!(played.shown, all_expected()[..1]);
    assert_eq!(played.outcome.unresolved, [12, 13]);
    assert!(played.outcome.warning().is_some());
}

/// An answer that repeats the source texts of these units.
fn copies(units: &[DetectedTextRegion]) -> String {
    let texts = units.iter().map(|unit| unit.source_text.as_str());
    keyed(&texts.collect::<Vec<_>>())
}

#[test]
fn a_copied_screen_waits_for_one_other_model_and_no_more() {
    let units = units();
    let same = copies(&units);
    let sources = units.iter().map(|unit| (unit.id, unit.source_text.clone()));
    let sources = sources.collect::<Vec<_>>();
    // The next model translates: the copies are never shown.
    let played = play(&units, &[Reply::Whole(same.clone()), Reply::Good], 6);
    assert_only_right_texts(&played, "a copied screen");
    assert_eq!(played.texts(), all_expected());
    // It copies as well, fails, or does not exist: the text was right as it stood.
    for rest in [
        vec![Reply::Whole(same.clone())],
        vec![Reply::Cut(String::new())],
        vec![Reply::Whole("I can't help with that.".into())],
        vec![],
    ] {
        let asks = rest.len() + 1;
        let mut script = vec![Reply::Whole(same.clone())];
        script.extend(rest);
        script.extend((1..asks).map(|_| Reply::Good));
        let played = play(&units, &script, 6);
        assert_eq!(played.shown.len(), 3);
        assert_eq!(played.texts(), sources);
        assert_eq!(played.asked.len(), asks);
    }
}

#[test]
fn models_that_never_answered_do_not_use_up_the_second_opinion() {
    let units = units();
    let script = [
        Reply::Cut(String::new()),
        Reply::Whole("busy".into()),
        Reply::Whole(copies(&units)),
        Reply::Good,
    ];
    let played = play(&units, &script, 6);
    assert_eq!(played.texts(), all_expected());
    assert_eq!(played.asked.len(), 4);
}

#[test]
fn a_cut_copy_is_reviewed_with_the_missing_units() {
    let units = units();
    let same = copies(&units);
    let second = same.find(",\"2\"").unwrap();
    let script = [Reply::Cut(same[..second].into()), Reply::Good];
    let played = play(&units, &script, 6);
    assert_eq!(played.asked, [vec![11, 12, 13], vec![11, 12, 13]]);
    assert_eq!(played.texts(), all_expected());
    // Without a working reviewer the copies return and only the missing unit stays open.
    let script = [Reply::Cut(same[..second].into()), Reply::Cut(String::new())];
    let played = play(&units, &script, 6);
    assert_eq!(played.shown.len(), 2);
    assert_eq!(played.outcome.unresolved, [13]);
}

#[test]
fn names_and_text_in_the_target_language_may_stay_as_they_are() {
    for (source, output) in [
        (
            "Example Extended Product Name and",
            "Example Extended Product Name và",
        ),
        (
            "Example Extended Product Name",
            "Example Extended Product Name",
        ),
        ("文字列の表示設定", "文字列の表示設定"),
        ("version 123.456", "versión 123.456"),
    ] {
        let mut unit = candidate(1, 0);
        unit.source_text = source.into();
        let played = play(&[unit], &[Reply::Whole(keyed(&[output]))], 6);
        assert_eq!(played.texts(), [(1, output.to_owned())]);
    }
}

#[test]
fn results_follow_the_order_of_the_screen_and_not_of_the_answers() {
    let units = [candidate(1, 80), candidate(2, 20)];
    let script = [
        Reply::Whole(r#"{"translations":{"0":"lower"}}"#.into()),
        Reply::Whole(r#"{"translations":{"0":"upper"}}"#.into()),
    ];
    let played = play(&units, &script, 6);
    assert_eq!(played.shown, [(1, "lower".into()), (2, "upper".into())]);
    assert_eq!(played.texts(), [(2, "upper".into()), (1, "lower".into())]);
}
