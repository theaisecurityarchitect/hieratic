//! Where the code that Hieratic is built from comes from.

/// `cargo deny` allows the place of the sister projects as a whole; this
/// checks that everything comes from crates.io, but for the
/// layer shared with Kheru, the encryption shared with Heseb, the templates
/// and the reader of PDF pages shared with Medu and the diagrams of Iteru, each at one fixed commit.
#[test]
fn only_known_sources() {
    let lock = include_str!("../../../Cargo.lock");
    let mut shared = 0;
    for line in lock.lines().filter(|l| l.starts_with("source = ")) {
        let source = line.trim_start_matches("source = ").trim_matches('"');
        if source == "registry+https://github.com/rust-lang/crates.io-index" {
            continue;
        }
        let commit = source
            .strip_prefix("git+https://github.com/theaisecurityarchitect/")
            .and_then(|rest| {
                rest.strip_prefix("kheru.git?rev=")
                    .or(rest.strip_prefix("heseb.git?rev="))
                    .or(rest.strip_prefix("medu.git?rev="))
                    .or(rest.strip_prefix("iteru.git?rev="))
            })
            .and_then(|rest| rest.split_once('#'));
        assert!(
            commit.is_some_and(|(rev, at)| rev == at && rev.len() == 40),
            "an unknown source: {source}"
        );
        shared += 1;
    }
    assert_eq!(shared, 5);
}
