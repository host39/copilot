//! Frozen synthetic oracle values from PostgreSQL REL_19_0 (UTF8, libc en_US.utf8).
//! The inputs are literal test data. No production query or opened row goes to SQL.
//! For ranks compare encode(float4send(...), 'hex') to catch one-ULP ordering changes.

use crate::repositories::search::scanner::{Kind, Scanner};
use crate::repositories::search::{ChatQuery, FileQuery, RetrievalQuery, lowercase, words};

fn lexemes(text: &str) -> Vec<String> {
    words(text).map(|(_, word)| word.into_owned()).collect()
}

#[test]
fn the_simple_dictionary_indexes_compounds_and_parts_in_parser_order() {
    let text = "safety-critical safety_critical";
    assert_eq!(
        lexemes(text),
        [
            "safety-critical",
            "safety",
            "critical",
            "safety",
            "critical"
        ]
    );
    assert_eq!(
        words(text).map(|(p, _)| p).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(
        lexemes("abc-123 a-1b foo_bar.cpp GLIBC_2.39 -7.65e-10"),
        [
            "abc",
            "-123",
            "a-1b",
            "a",
            "1b",
            "foo_bar.cpp",
            "glibc",
            "2.39",
            "-7.65e-10"
        ]
    );
    assert_eq!(
        lexemes("7,650 km and 7.5 mm 2.13.0"),
        ["7", "650", "km", "and", "7.5", "mm", "2.13.0"]
    );
}

#[test]
fn parser_replays_hosts_and_paths_and_keeps_raw_spans() {
    let text = "test+sign@x.com https://example.invalid/path?v=123";
    assert_eq!(
        Scanner::new(text).collect::<Vec<_>>(),
        [
            (Kind::AsciiWord, "test"),
            (Kind::Space, "+"),
            (Kind::Email, "sign@x.com"),
            (Kind::Space, " "),
            (Kind::Protocol, "https://"),
            (Kind::Url, "example.invalid/path?v=123"),
            (Kind::Host, "example.invalid"),
            (Kind::UrlPath, "/path?v=123")
        ]
    );
    let url = "https://example.invalid/path?v=123";
    assert!(!ChatQuery::new(url).matches(url));
    assert_eq!(FileQuery::new(url).matches(url), [1, 2]);
}

#[test]
fn symbols_and_marks_follow_simple_lowercase_without_case_folding() {
    assert_eq!(lowercase("ΣΣ İ I Straße"), "σσ i i straße");
    assert_eq!(
        lexemes("Café CAFÉ cafe\u{301} トラック 검색 abc½xyz"),
        [
            "café",
            "café",
            "cafe\u{301}",
            "トラック",
            "검색",
            "abc",
            "xyz"
        ]
    );
    assert!(!ChatQuery::new("café").matches("cafe\u{301}"));
    assert!(!ChatQuery::new("STRASSE").matches("Straße"));
    assert!(lexemes("<script>hide</script> &amp; <!-- comment -->").is_empty());
}

#[test]
fn eligibility_precedes_ranking_and_preserves_prefix_phrases() {
    let query = ChatQuery::new("safety-crit");
    assert_eq!(
        query.rank("safety-critical warning").map(f32::to_bits),
        Some(0x3e89_2266)
    );
    assert_eq!(query.rank("safety critical warning"), None);
    assert!(!query.matches("safety-crash critical warning"));
    assert_eq!(ChatQuery::new("val valv").rank("valve"), Some(1e-20));
    assert_eq!(RetrievalQuery::new("val valv").rank("valve"), None);
    assert!(ChatQuery::new("val log").matches("logic valve"));
    assert!(!ChatQuery::new("val log").matches("valve"));
}

#[test]
fn chat_rank_uses_byte_sorted_expansions_and_pair_distances() {
    let cases = [
        ("foo", "foo foos foobars", 0x3e3a_c155),
        ("foo", "foo foo foo", 0x3da9_768b),
        ("val log", "valve valve log", 0x3e40_59bd),
        ("val log", "logic log valve", 0x3dc9_bad1),
        ("val log", "valve maintenance log", 0x3dc9_bad1),
    ];
    for (query, text, bits) in cases {
        assert_eq!(
            ChatQuery::new(query).rank(text).map(f32::to_bits),
            Some(bits),
            "{text}"
        );
    }
}

#[test]
fn punctuation_never_becomes_an_absent_or_wildcard_query() {
    for input in ["", "!? _ /", "&amp;"] {
        assert_eq!(ChatQuery::new(input).rank("anything"), None);
        assert_eq!(RetrievalQuery::new(input).rank("anything"), None);
        assert!(FileQuery::new(input).matches("anything").is_empty());
    }
}

#[test]
fn exact_retrieval_counts_each_position_once_and_caps_frequent_terms() {
    let query = RetrievalQuery::new("unseen a a");
    assert_eq!(query.rank("a a a"), Some(0.3));
    assert_eq!(query.rank(&"a ".repeat(13)), Some(1.300_000_1));
    assert_eq!(query.rank(&"a ".repeat(300)), Some(25.5));
    let text = format!("{}a b a", "other ".repeat(16_383));
    assert_eq!(query.rank(&text), Some(0.1));
    assert_eq!(RetrievalQuery::new("a b").rank(&text), Some(0.2));
    assert_eq!(ChatQuery::new("a b").rank(&text), Some(1e-20));
}

#[test]
fn long_lexemes_are_skipped_by_byte_length_before_counting_positions() {
    let text = format!("{} {} x", "é".repeat(1024), "a".repeat(2047));
    let positions: Vec<_> = words(&text).map(|(p, word)| (p, word.len())).collect();
    assert_eq!(positions, [(1, 2047), (2, 1)]);
    assert_eq!(words(&"é".repeat(1023)).count(), 1);
    let text = format!("{}final", "A_".repeat(10_000));
    assert!(ChatQuery::new("final").matches(&text));
}

#[test]
fn file_coverage_counts_words_once_including_unmatched_words_in_total_weight() {
    let query = FileQuery::new("safety-critical safety");
    assert_eq!(query.len(), 3);
    assert_eq!(query.matches("safety safety"), [1]);
    assert_eq!(query.matches("safety critical"), [0, 1]);
    assert_eq!(query.matches("safety-critical"), [0, 1, 2]);
    let weights = query.weights(8, &[3, 2, 0]);
    assert_eq!(query.score(&[0, 1], &weights).to_bits(), 0x3ede_b943);
    assert_eq!(query.score(&[], &weights), 0.0);
    assert_eq!(query.score(&[0, 1, 2], &weights), 1.0);
}

#[test]
fn file_ties_use_covers_of_reparsed_clauses_instead_of_exact_or() {
    let text = "safety-critical";
    assert_eq!(FileQuery::new(text).rank(text), 0.2);
    assert_eq!(RetrievalQuery::new(text).rank(text), Some(0.3));
}

#[test]
fn headlines_cover_the_terms_without_duplicating_compounds_or_tags() {
    let cases = [
        (
            "needle",
            "one two three four five six seven eight nine ten eleven twelve needle.",
            "five six seven eight nine ten eleven twelve needle.",
        ),
        (
            "val log",
            "valve log with a line\nbreak and safe closing words.",
            "valve log with a line break and safe",
        ),
        (
            "foo",
            "here is a foo-test and a <b>bar</b> and more.",
            "here is a foo-test and a bar and more.",
        ),
        (
            "safety-crit",
            "safety-critical warning",
            "safety-critical warning",
        ),
        (
            "abc",
            "abc and foo bar cat dog one two three four five",
            "abc and foo bar cat dog one two three",
        ),
    ];
    for (query, text, expected) in cases {
        assert_eq!(ChatQuery::new(query).snippet(text), expected, "{text}");
    }
}

#[test]
fn dense_and_distant_matches_preserve_pair_rounding_and_the_window_limit() {
    let query = ChatQuery::new("cat dog");
    let dense = "cat dog ".repeat(255);
    assert_eq!(query.rank(&dense).map(f32::to_bits), Some(0x3f7f_fffb));
    assert_eq!(query.snippet(&dense), "cat dog cat dog cat dog cat dog");
    let distant = format!("cat {}dog", "longword ".repeat(155));
    assert_eq!(query.rank(&distant).map(f32::to_bits), Some(0x24e6_9595));
    assert_eq!(
        query.snippet(&distant),
        format!("cat{}", " longword".repeat(23))
    );
}
