//! Safe CommonMark rendering for generated reports and other text previews.

use pulldown_cmark::{html, Options, Parser};

/// Converts Markdown to display HTML while treating input HTML as plain text.
/// Report text includes card titles, so escaping first is essential: a title
/// must never be able to inject script or markup into the WebView.
pub fn render(source: &str) -> String {
    let escaped = source.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut output = String::new();
    html::push_html(&mut output, Parser::new_ext(&escaped, Options::all()));
    output
}
