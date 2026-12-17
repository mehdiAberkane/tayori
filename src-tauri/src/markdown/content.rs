//! Contenu nettoyé du lecteur → Markdown.

use url::Url;

use super::{destination, escape, paragraph, push_escaped};
use crate::reader::{Node, Sanitized};

/// Fin de ligne voulue dans un paragraphe (`<br>`).
const BREAK: &str = "\\\n";

/// Contenu d'un article, sans ligne vide en trop.
pub fn render(content: &Sanitized) -> String {
    blocks(&content.nodes, &content.images).join("\n\n")
}

fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "hr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "blockquote"
            | "pre"
            | "figure"
            | "figcaption"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "caption"
    )
}

/// L'élément est un bloc, ou en contient un (`<strong><p>…`).
fn holds_block(node: &Node) -> bool {
    match node {
        Node::Element { tag, children } => is_block(tag) || children.iter().any(holds_block),
        // Un lien reste un lien, même autour d'un paragraphe.
        _ => false,
    }
}

fn blocks(nodes: &[Node], images: &[Url]) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for node in nodes {
        if let Node::Element { tag, children } = node
            && holds_block(node)
        {
            flush(&mut out, &mut line);
            block(&mut out, tag, children, images);
        } else {
            inline(&mut line, node, images);
        }
    }
    flush(&mut out, &mut line);
    out
}

fn flush(out: &mut Vec<String>, line: &mut String) {
    let text = paragraph(trim_breaks(line));
    if !text.is_empty() {
        out.push(text);
    }
    line.clear();
}

/// Sans blanc ni fin de ligne au bord : un `\` seul s'y afficherait.
fn trim_breaks(mut text: &str) -> &str {
    loop {
        let next = text.trim_matches([' ', '\n']);
        let next = next.strip_prefix(BREAK).unwrap_or(next);
        // Le `\n` final vient d'être retiré : il reste le `\` qui le précédait,
        // reconnu à son nombre impair (un `\` du texte est toujours doublé).
        let slashes = next.len() - next.trim_end_matches('\\').len();
        let next = if slashes % 2 == 1 {
            &next[..next.len() - 1]
        } else {
            next
        };
        if next.len() == text.len() {
            return text;
        }
        text = next;
    }
}

fn block(out: &mut Vec<String>, tag: &str, children: &[Node], images: &[Url]) {
    match tag {
        "hr" => out.push("---".to_owned()),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let text = one_line(children, images);
            if !text.is_empty() {
                // Le titre de l'article est le seul de premier niveau.
                let level = usize::from(tag.as_bytes()[1] - b'0') + 1;
                out.push(format!("{} {text}", "#".repeat(level.min(6))));
            }
        }
        "ul" | "ol" => out.extend(list(tag == "ol", children, images)),
        "blockquote" => {
            let inner = blocks(children, images).join("\n\n");
            if !inner.is_empty() {
                out.push(prefixed(&inner, "> ", "> "));
            }
        }
        "pre" => {
            let mut code = String::new();
            raw_text(&mut code, children);
            out.extend(fenced(&code));
        }
        "table" => out.extend(table(children, images)),
        _ => out.extend(blocks(children, images)),
    }
}

/// Préfixe la première ligne, puis les suivantes ; une ligne vide reste courte.
fn prefixed(text: &str, first: &str, next: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let prefix = if i == 0 { first } else { next };
            format!("{prefix}{line}").trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

fn list(ordered: bool, children: &[Node], images: &[Url]) -> Option<String> {
    let mut items = Vec::new();
    for child in children {
        let parts = match child {
            Node::Element {
                tag: "li",
                children,
            } => blocks(children, images),
            // Hors d'un `<li>`, un blanc ne fait pas une entrée.
            other => blocks(std::slice::from_ref(other), images),
        };
        if parts.is_empty() {
            continue;
        }
        let marker = if ordered {
            format!("{}. ", items.len() + 1)
        } else {
            "- ".to_owned()
        };
        let indent = " ".repeat(marker.len());
        items.push(prefixed(&parts.join("\n\n"), &marker, &indent));
    }
    (!items.is_empty()).then(|| items.join("\n"))
}

/// Code tel quel, dans une clôture plus longue que tout ce qu'il contient.
fn fenced(code: &str) -> Option<String> {
    let code: String = code
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !super::is_invisible(*c))
        .collect();
    let code = code.trim_matches('\n').trim_end();
    if code.is_empty() {
        return None;
    }
    let fence = "`".repeat(longest_run(code).max(2) + 1);
    Some(format!("{fence}\n{code}\n{fence}"))
}

fn longest_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// Texte brut, balises ignorées (dans du code).
fn raw_text(out: &mut String, nodes: &[Node]) {
    for node in nodes {
        match node {
            Node::Text { text } => out.push_str(text),
            Node::Element { tag: "br", .. } => out.push('\n'),
            Node::Element { children, .. } | Node::Link { children, .. } => {
                raw_text(out, children);
            }
            Node::Image { .. } => {}
        }
    }
}

fn table(children: &[Node], images: &[Url]) -> Vec<String> {
    let mut caption = Vec::new();
    let mut rows = Vec::new();
    table_rows(children, images, &mut caption, &mut rows);
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return caption;
    }
    let mut lines = Vec::new();
    for (i, mut row) in rows.into_iter().enumerate() {
        row.resize(width, String::new());
        lines.push(format!("| {} |", row.join(" | ")));
        if i == 0 {
            lines.push(format!("|{}", " --- |".repeat(width)));
        }
    }
    caption.push(lines.join("\n"));
    caption
}

fn table_rows(
    nodes: &[Node],
    images: &[Url],
    caption: &mut Vec<String>,
    rows: &mut Vec<Vec<String>>,
) {
    for node in nodes {
        match node {
            Node::Element {
                tag: "tr",
                children,
            } => {
                let cells: Vec<String> = children
                    .iter()
                    .filter_map(|cell| match cell {
                        Node::Element {
                            tag: "td" | "th",
                            children,
                        } => Some(one_line(children, images)),
                        _ => None,
                    })
                    .collect();
                if !cells.is_empty() {
                    rows.push(cells);
                }
            }
            Node::Element {
                tag: "caption",
                children,
            } => caption.extend(blocks(children, images)),
            Node::Element { children, .. } => table_rows(children, images, caption, rows),
            _ => {}
        }
    }
}

/// Contenu sur une seule ligne (titre, case de tableau, texte d'un lien).
fn one_line(nodes: &[Node], images: &[Url]) -> String {
    let mut out = String::new();
    for node in nodes {
        inline(&mut out, node, images);
    }
    trim_breaks(&out).replace(BREAK, " ")
}

fn inline(out: &mut String, node: &Node, images: &[Url]) {
    match node {
        Node::Text { text } => push_escaped(out, text),
        Node::Image { index, alt } => {
            let alt = escape(alt);
            let label = if alt.is_empty() {
                "Image".to_owned()
            } else {
                format!("Image : {alt}")
            };
            match images.get(*index) {
                Some(url) => out.push_str(&format!("[{label}]({})", destination(url))),
                None => out.push_str(&label),
            }
        }
        Node::Link { href, children, .. } => {
            let mut text = String::new();
            for child in children {
                // Un lien ne peut pas en contenir un autre : l'image laisse son nom.
                match child {
                    Node::Image { alt, .. } => push_escaped(&mut text, alt),
                    other => inline(&mut text, other, &[]),
                }
            }
            let text = trim_breaks(&text).replace(BREAK, " ");
            let Ok(url) = Url::parse(href) else {
                out.push_str(&text);
                return;
            };
            if text.is_empty() {
                out.push_str(&destination(&url));
            } else {
                out.push_str(&format!("[{text}]({})", destination(&url)));
            }
        }
        Node::Element { tag, children } => match *tag {
            "br" => {
                out.truncate(out.trim_end_matches(' ').len());
                out.push_str(BREAK);
            }
            "code" => {
                let mut code = String::new();
                raw_text(&mut code, children);
                push_code(out, &code);
            }
            "em" => wrapped(out, "*", children, images),
            "strong" => wrapped(out, "**", children, images),
            "s" => wrapped(out, "~~", children, images),
            _ => {
                let separate = is_block(tag);
                if separate {
                    push_escaped(out, " ");
                }
                for child in children {
                    inline(out, child, images);
                }
                if separate {
                    push_escaped(out, " ");
                }
            }
        },
    }
}

/// Entoure d'une marque, les blancs du bord restant dehors (sinon elle
/// s'afficherait telle quelle).
fn wrapped(out: &mut String, mark: &str, children: &[Node], images: &[Url]) {
    let mut inner = String::from(" ");
    for child in children {
        inline(&mut inner, child, images);
    }
    let text = trim_breaks(&inner);
    if text.is_empty() {
        push_escaped(out, " ");
        return;
    }
    let starts_blank = matches!(children.first(), Some(Node::Text { text }) if text.starts_with(char::is_whitespace));
    if starts_blank {
        push_escaped(out, " ");
    }
    out.push_str(&format!("{mark}{text}{mark}"));
    if inner.ends_with([' ', '\n']) {
        push_escaped(out, " ");
    }
}

/// Code dans une ligne, entre assez de « ` » pour ne pas être refermé.
fn push_code(out: &mut String, code: &str) {
    let code: String = code
        .chars()
        .filter(|c| c.is_whitespace() || !super::is_invisible(*c))
        .collect();
    let code = code.split_whitespace().collect::<Vec<_>>().join(" ");
    if code.is_empty() {
        return;
    }
    let ticks = "`".repeat(longest_run(&code) + 1);
    let pad = if code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    out.push_str(&format!("{ticks}{pad}{code}{pad}{ticks}"));
}
