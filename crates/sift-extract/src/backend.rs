//! The trafilatura calls, on the `trafilatura-rust` crate.
//!
//! `trafilatura-rust` ports Python trafilatura 2.3.1 module by module, which
//! is why it was picked over the Go-lineage `trafilatura` crate (measured in
//! Phase 5: 85% of corpus pages byte-identical on the `extract` step against
//! 4%). Its known gaps against Python, all upstream of this crate:
//!
//! - fast mode only: Python's `compare_extraction` (readability, then
//!   jusText) never runs, which is the larger share of the differences;
//! - html5ever builds the tree, where Python has lxml/libxml2;
//! - its own input bounds (`max_nodes`, `max_input_bytes`), which reject
//!   pages Python would still parse.
//!
//! The metadata call goes through the crate's `__internals` API because its
//! public surface has no standalone `extract_metadata`; the version is pinned
//! exactly in Cargo.toml for that reason.

use std::collections::HashSet;
use std::sync::LazyLock;

use trafilatura_rust::__internals as internals;
use trafilatura_rust::{Call, Extractor, Focus, Format, Input, Options};

use crate::{Backend, PageMetadata};

static MARKDOWN_RECALL: LazyLock<Extractor> = LazyLock::new(|| {
    Options::new()
        .format(Format::Markdown)
        .focus(Focus::Recall)
        .build()
});

/// [`Backend`] on `trafilatura-rust`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrafilaturaBackend;

impl Backend for TrafilaturaBackend {
    fn extract_markdown(&self, html: &str) -> Option<String> {
        MARKDOWN_RECALL
            .extract(&Input::text(html), &Call::default())
            .ok()
    }

    fn html2txt(&self, html: &str) -> Option<String> {
        trafilatura_rust::html2txt(&Input::text(html), true, &Call::default()).ok()
    }

    fn metadata(&self, html: &str) -> Option<PageMetadata> {
        let call = Call::default();
        let limits = internals::ParseLimits::default();
        // `load_html` returning None gives Python an empty Document, which
        // reads exactly like no metadata.
        let mut tree = internals::load_html(
            internals::HtmlInput::Str(html),
            internals::MAX_FILE_SIZE,
            &limits,
            &call,
        )
        .ok()?;
        let root = tree.root();
        let document =
            internals::extract_metadata(&mut tree, root, None, None, true, &HashSet::new(), &call)
                .ok()?;
        Some(PageMetadata {
            title: document.title,
            description: document.description,
            author: document.author,
        })
    }
}
