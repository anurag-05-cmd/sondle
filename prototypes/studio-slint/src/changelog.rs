// GitHub release bodies are untrusted. Render only text and never load remote content.
pub(super) fn render(raw: &str) -> String {
    let body = raw.replace("\r\n", "\n").replace('\r', "\n");
    let body = if !body.contains('\n') {
        body.replace("\\r\\n", "\n").replace("\\n", "\n")
    } else {
        body
    };
    let mut out = String::new();
    let mut code = false;
    let mut blank = false;
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            continue;
        }
        if line.is_empty() || matches!(line, "---" | "***" | "___") {
            blank = true;
            continue;
        }
        if code {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let heading = line.trim_start_matches('#').starts_with(' ') && line.starts_with('#');
        let line = if heading {
            line.trim_start_matches('#').trim()
        } else {
            line
        };
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix));
        let mut text = bullet
            .unwrap_or(line)
            .trim_start_matches("> ")
            .replace("**", "")
            .replace("__", "")
            .replace('`', "")
            .replace("~~", "")
            .replace("&amp;", "&")
            .replace("<br>", "\n")
            .replace("<br/>", "\n");
        // Preserve link labels without turning unsigned release text into actions.
        let mut pos = 0;
        while let Some(start) = text[pos..].find("](") {
            let close = pos + start;
            let Some(end) = text[close + 2..].find(')') else {
                break;
            };
            let Some(open) = text[..close].rfind('[') else {
                pos = close + 2;
                continue;
            };
            text.replace_range(close..close + end + 3, "");
            text.remove(open);
            pos = close - 1;
        }
        if (blank || heading) && !out.is_empty() {
            out.push('\n')
        }
        blank = false;
        if bullet.is_some() {
            out.push_str("•  ")
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .collect();
        if heading {
            out.push_str(&text.to_uppercase())
        } else {
            out.push_str(&text)
        }
        out.push('\n');
    }
    if out.trim().is_empty() {
        return "No release notes were provided.".into();
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_github_notes() {
        assert_eq!(
            render("## Fixes\r\n- **Cloud** and [player](https://example.org)\n* `Reopen`"),
            "FIXES\n•  Cloud and player\n•  Reopen"
        );
        assert_eq!(
            render("### Changes\\n+ 新しい [音](url)"),
            "CHANGES\n•  新しい 音"
        );
        assert!(render(&"song ".repeat(2000)).len() > 9000);
        assert_eq!(render(""), "No release notes were provided.");
    }
}
