//! Pure demo-graph seed specification (English/Japanese example).

use hippocompass_core::LinkKind;

pub struct DemoThought {
    pub key: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    pub thought_type: Option<&'static str>,
    pub tags: &'static [&'static str],
}

pub struct DemoLink {
    pub source: &'static str,
    pub target: &'static str,
    pub kind: LinkKind,
    pub label: Option<&'static str>,
    pub color: Option<&'static str>,
}

pub struct DemoGraph {
    pub thoughts: Vec<DemoThought>,
    pub links: Vec<DemoLink>,
}

/// The sample brain seeded when the database is empty.
pub fn demo_graph() -> DemoGraph {
    DemoGraph {
        thoughts: vec![
            DemoThought {
                key: "language",
                title: "Language",
                note: "Languages I'm learning. A shared parent for English and Japanese.",
                thought_type: Some("category"),
                tags: &["language"],
            },
            DemoThought {
                key: "english",
                title: "English",
                note: "English language learning.",
                thought_type: Some("language"),
                tags: &["language", "english"],
            },
            DemoThought {
                key: "japanese",
                title: "Japanese",
                note: "日本語の学習。Japanese language learning.",
                thought_type: Some("language"),
                tags: &["language", "japanese"],
            },
            DemoThought {
                key: "english_vocab",
                title: "Vocabulary",
                note: "English words I am collecting.",
                thought_type: Some("vocabulary"),
                tags: &["english", "vocabulary"],
            },
            DemoThought {
                key: "japanese_vocab",
                title: "語彙",
                note: "Japanese vocabulary I am collecting.",
                thought_type: Some("vocabulary"),
                tags: &["japanese", "vocabulary"],
            },
            DemoThought {
                key: "apple_en",
                title: "apple",
                note: "An apple (fruit). English word.",
                thought_type: Some("word"),
                tags: &["english", "word", "fruit"],
            },
            DemoThought {
                key: "apple_ja",
                title: "りんご",
                note: "Apple (fruit) in Japanese.",
                thought_type: Some("word"),
                tags: &["japanese", "word", "fruit"],
            },
        ],
        links: vec![
            DemoLink {
                source: "language",
                target: "english",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "language",
                target: "japanese",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "english",
                target: "english_vocab",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "japanese",
                target: "japanese_vocab",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "english_vocab",
                target: "apple_en",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "japanese_vocab",
                target: "apple_ja",
                kind: LinkKind::Child,
                label: None,
                color: None,
            },
            DemoLink {
                source: "apple_en",
                target: "apple_ja",
                kind: LinkKind::Jump,
                label: Some("same meaning (apple ↔ りんご)"),
                color: Some("#c9a227"),
            },
            DemoLink {
                source: "english_vocab",
                target: "japanese_vocab",
                kind: LinkKind::Jump,
                label: Some("combined vocabulary"),
                color: Some("#6f8799"),
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_spec_has_english_japanese_structure() {
        let graph = demo_graph();
        assert_eq!(graph.thoughts.len(), 7);
        assert_eq!(graph.links.len(), 8);
        assert!(graph.links.iter().any(|link| {
            link.source == "apple_en" && link.target == "apple_ja" && link.kind == LinkKind::Jump
        }));
        assert!(graph.links.iter().any(|link| {
            link.source == "language" && link.target == "japanese" && link.kind == LinkKind::Child
        }));
    }
}
