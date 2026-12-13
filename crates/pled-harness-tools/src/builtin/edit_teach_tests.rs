use super::*;

fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line number {i}\n")).collect()
}

#[test]
fn not_found_points_at_the_closest_region_and_shows_the_differing_line() {
    let mut body = numbered(30);
    body.push_str("fn compute(a: u32) -> u32 {\n    let total = a * 2;\n    total + 1\n}\n");
    body.push_str(&numbered(10));
    let old = "fn compute(a: u32) -> u32 {\n    let total = a * 3;\n    total + 1\n}";
    let message = not_found("src/x.rs", &body, old, false);
    // First and last lines match: the anchored region is named, not applied.
    assert!(
        message.contains("Closest region: lines 31-34, whose first and last lines match"),
        "{message}"
    );
    assert!(
        message.contains("-    32 |     let total = a * 2;"),
        "{message}"
    );
    assert!(
        message.contains("+       |     let total = a * 3;"),
        "{message}"
    );
    // Without matching anchors, the lines that do match vote for the region.
    let old = "fn compute(a: u64) -> u32 {\n    let total = a * 2;\n    total + 1\n}";
    let message = not_found("src/x.rs", &body, old, false);
    assert!(
        message.contains("lines 31-34, where 3 of your 4 lines match"),
        "{message}"
    );
}

#[test]
fn a_stale_file_says_which_matching_was_off_and_why() {
    let message = not_found("a.rs", "alpha\n", "beta gamma delta", true);
    assert!(
        message.contains("You have not seen a.rs as it is now"),
        "{message}"
    );
    assert!(message.contains("read it again"), "{message}");
}

#[test]
fn an_indentation_mismatch_lists_the_columns_without_text() {
    let message = indentation_mismatch(
        "a.py",
        &Mismatch {
            rows: vec![(2, 4, 0), (3, 8, 4), (4, 4, 4)],
        },
    );
    assert!(
        message.contains("line 3: 8 in the file, 4 in yours"),
        "{message}"
    );
    assert!(message.contains("different structure"), "{message}");
}

#[test]
fn a_long_equal_prefix_does_not_hide_the_difference() {
    let body: String = (1..=80).map(|i| format!("    step_{i}();\n")).collect();
    let mut old: String = (1..=79).map(|i| format!("    step_{i}();\n")).collect();
    old.push_str("    step_eighty();\n");
    let message = not_found("a.rs", &body, &old, false);
    assert!(message.contains("step_eighty"), "{message}");
    assert!(message.lines().count() < 20, "{message}");
}

#[test]
fn not_found_falls_back_to_the_most_similar_line() {
    let body = "alpha\nlet configuration_value = read_config(path);\nomega\n";
    let message = not_found(
        "c.rs",
        body,
        "let configuraton_value = read_conf(path);",
        false,
    );
    assert!(message.contains("line 2"), "{message}");
    assert!(message.contains("similar"), "{message}");
}

#[test]
fn not_found_says_so_when_nothing_resembles_it() {
    let message = not_found(
        "c.rs",
        "alpha\nbeta\n",
        "completely unrelated text here",
        false,
    );
    assert!(message.contains("No line of it resembles"), "{message}");
}

#[test]
fn ambiguity_lists_every_line_and_the_three_ways_out() {
    let body = "x\nfoo\ny\nfoo\nfoo\n";
    let hits: Vec<Hit> = [2usize, 8, 12]
        .iter()
        .map(|&at| Hit {
            range: at..at + 3,
            replacement: None,
        })
        .collect();
    let message = ambiguous("old_string", "f.txt", Some(Strategy::Exact), body, &hits);
    assert!(
        message.contains("3 places in f.txt, at lines 2, 4, 5"),
        "{message}"
    );
    for way in ["surrounding lines", "replace_all", "occurrence"] {
        assert!(message.contains(way), "{message}");
    }
    let lenient = ambiguous(
        "old_string",
        "f.txt",
        Some(Strategy::Indentation),
        body,
        &hits,
    );
    assert!(lenient.contains("by indentation matching"), "{lenient}");
}

#[test]
fn a_regex_miss_suggests_the_flag_that_would_match() {
    let body = "Hello World\nfoo\nbar\n";
    assert!(regex_not_found("f", body, "hello").contains("(?i)"));
    assert!(regex_not_found("f", body, "foo.bar").contains("(?s)"));
    let message = regex_not_found("f", body, r"World\d+");
    assert!(message.contains("    1 | Hello World"), "{message}");
}

#[test]
fn ambiguity_past_twenty_matches_is_summarised() {
    let body = "x\n".repeat(30);
    let hits: Vec<Hit> = (0..30)
        .map(|i| Hit {
            range: i * 2..i * 2 + 1,
            replacement: None,
        })
        .collect();
    let message = ambiguous("pattern", "f", None, &body, &hits);
    assert!(message.contains("… and 10 more"), "{message}");
    let past = past_last("pattern", "f", 31, &body, &hits);
    assert!(
        past.contains("occurrence 31 is past the last of the 30"),
        "{past}"
    );
}
