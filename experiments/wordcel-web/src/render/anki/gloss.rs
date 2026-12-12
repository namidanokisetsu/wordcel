use super::*;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Default)]
pub(super) struct Gloss {
    titles: HashMap<String, IndexSet<String>>,
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn tag(node: &Value) -> bool {
    let data = &node["data"];
    data["content"] != "forms-label"
        && (data["class"] == "tag"
            || matches!(
                data["content"].as_str(),
                Some("tag" | "part-of-speech-info")
            ))
}

fn label(text: &str) -> &str {
    match text {
        "noun (common) (futsuumeishi)" => "noun",
        "noun or participle which takes the aux. verb suru" => "suru",
        "transitive verb" => "transitive",
        "intransitive verb" => "intransitive",
        "female given name or forename" => "female name",
        "female given name" => "female name",
        "male given name or forename" => "male name",
        "male given name" => "male name",
        "given name or forename, gender not specified" => "given name",
        "family or surname" => "surname",
        "place name" => "place",
        "adjective (keiyoushi)" => "i-adjective",
        "adjectival nouns or quasi-adjectives (keiyodoshi)" => "na-adjective",
        "adverb (fukushi)" => "adverb",
        "expressions (phrases, clauses, etc.)" => "expression",
        "other surface forms and readings" => "forms",
        "unclassified" => "unclassified",
        "vt" => "transitive",
        "vi" => "intransitive",
        _ => text,
    }
}

fn text(node: &Value) -> String {
    match node {
        Value::Array(values) => values.iter().map(text).collect(),
        Value::Object(_) => text(&node["content"]),
        _ => node.as_str().unwrap_or_default().into(),
    }
}

fn alt(node: &Value) -> Option<&str> {
    match node {
        Value::Array(values) => values.iter().find_map(alt),
        Value::Object(_) => node["data"]["alt"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or_else(|| alt(&node["content"])),
        _ => None,
    }
}

impl Gloss {
    fn tags(&mut self, nodes: &[Value]) -> String {
        static SENSE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)^JMdict Sense #\d+$").unwrap());
        let descriptions: IndexSet<_> = nodes
            .iter()
            .map(|n| {
                text(&n["content"])
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|s| !s.is_empty() && !SENSE.is_match(s))
            .collect();
        if descriptions.is_empty() {
            return String::new();
        }
        let labels = descriptions
            .iter()
            .map(|s| label(s))
            .collect::<IndexSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(" · ");
        let titles = self.titles.entry(labels.clone()).or_default();
        titles.extend(descriptions);
        let title = titles
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ");
        format!(
            r#"<span title="{}">[{}]</span> "#,
            field(&title),
            field(&labels)
        )
    }

    fn node(&mut self, node: &Value) -> String {
        if let Some(s) = node.as_str() {
            return plain(s);
        }
        if let Some(mut children) = node.as_array().map(Vec::as_slice) {
            let mut out = String::new();
            while !children.is_empty() {
                let n = children.iter().take_while(|v| tag(v)).count();
                if n > 0 {
                    out.push_str(&self.tags(&children[..n]));
                } else {
                    out.push_str(&self.node(&children[0]));
                }
                children = &children[n.max(1)..];
            }
            return out;
        }
        if !node.is_object() {
            return String::new();
        }
        if tag(node) {
            return self.tags(std::slice::from_ref(node));
        }
        let inner = &node["content"];
        let name = node["tag"].as_str().unwrap_or_default();
        match name {
            "rt" | "rp" => return String::new(),
            "ruby" => {
                let mut out = String::from("<ruby>");
                for child in inner
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(inner))
                {
                    if child["tag"] == "rt" {
                        write!(out, "<rt>{}</rt>", self.node(&child["content"])).unwrap();
                    } else if child["tag"] != "rp" {
                        out.push_str(&self.node(child));
                    }
                }
                out.push_str("</ruby>");
                return out;
            }
            "a" => return alt(inner).map(plain).unwrap_or_else(|| self.node(inner)),
            "br" => return "<br>".into(),
            "img" => return image(node),
            _ => {}
        }
        let mut html = self.node(inner);
        if matches!(name, "span" | "div") && html.trim().is_empty() {
            return String::new();
        }
        let flow = node["dir"]
            .as_str()
            .or_else(|| node["style"]["direction"].as_str())
            .filter(|s| matches!(*s, "rtl" | "ltr"));
        let mut style = node["style"].as_object().cloned().unwrap_or_default();
        if matches!(name, "ul" | "ol") {
            for (key, value) in [
                ("marginTop", "0"),
                ("marginBottom", "0"),
                ("marginLeft", "0"),
                ("paddingLeft", "1.2em"),
            ] {
                style.insert(key.into(), value.into());
            }
        } else if matches!(name, "div" | "li") {
            for key in ["marginLeft", "paddingLeft", "textIndent"] {
                style.shift_remove(key);
            }
        }
        if matches!(name, "div" | "span")
            && flow.is_none()
            && style.is_empty()
            && !node["data"].as_object().is_some_and(|d| !d.is_empty())
        {
            return html;
        }
        let block = matches!(
            name,
            "div"
                | "ol"
                | "ul"
                | "li"
                | "details"
                | "summary"
                | "table"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
        );
        let cell = matches!(name, "th" | "td");
        let mut props = Vec::new();
        let mut layout = Vec::new();
        let mut border = false;
        for (k, v) in &style {
            let Some(v) = v.as_str().filter(|v| safe(v)) else {
                continue;
            };
            let property = match k.as_str() {
                "fontWeight" => "font-weight",
                "fontStyle" => "font-style",
                "fontSize" => "font-size",
                "color" => "color",
                "backgroundColor" => "background-color",
                "textDecorationLine" => "text-decoration",
                "fontFamily" => "font-family",
                "textTransform" => "text-transform",
                "fontVariant" => "font-variant",
                "whiteSpace" => "white-space",
                "lineHeight" => "line-height",
                "wordSpacing" => "word-spacing",

                "borderWidth" | "borderStyle" | "borderColor" => {
                    border = true;
                    continue;
                }
                _ if block || cell => {
                    let key = match k.as_str() {
                        "marginTop" => "margin-top",
                        "marginBottom" => "margin-bottom",
                        "marginLeft" => "margin-left",
                        "marginRight" => "margin-right",
                        "padding" => "padding",
                        "paddingTop" => "padding-top",
                        "paddingBottom" => "padding-bottom",
                        "paddingLeft" => "padding-left",
                        "paddingRight" => "padding-right",
                        "textAlign" => "text-align",
                        "textIndent" => "text-indent",

                        _ => continue,
                    };
                    layout.push(format!("{key}:{v}"));
                    continue;
                }
                _ => continue,
            };
            props.push(format!("{property}:{v}"));
        }
        props.extend(layout);
        if cell || name == "table" {
            let get = |key: &str| {
                style
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|s| safe(s) && !s.is_empty())
            };
            if get("borderStyle").is_some() || get("borderWidth").is_some() {
                props.push(
                    format!(
                        "border:{} {} {}",
                        get("borderWidth").unwrap_or("1px"),
                        get("borderStyle").unwrap_or("solid"),
                        get("borderColor").unwrap_or("")
                    )
                    .trim_end()
                    .into(),
                );
            } else if cell {
                props.push("border:1px solid".into());
            }
        } else if border {
            html = format!("[{html}]");
        }
        if !(block
            || cell
            || matches!(
                name,
                "span" | "b" | "strong" | "i" | "em" | "u" | "s" | "sub" | "sup" | "small"
            ))
        {
            return html;
        }
        let mut attrs = String::new();
        if !props.is_empty() {
            write!(attrs, r#" style="{}""#, escape(&props.join(";"))).unwrap();
        }
        if let Some(dir) = flow.filter(|_| block) {
            write!(
                attrs,
                r#" dir="{dir}" align="{}""#,
                if dir == "rtl" { "right" } else { "left" }
            )
            .unwrap();
        }
        if cell {
            for key in ["colSpan", "rowSpan"] {
                if let Some(n) = node[key].as_u64().filter(|n| (1..=100).contains(n)) {
                    write!(attrs, r#" {}="{n}""#, key.to_ascii_lowercase()).unwrap();
                }
            }
        }
        format!("<{name}{attrs}>{html}</{name}>")
    }
    pub(super) fn entry(&mut self, entry: &Entry) -> String {
        static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(" {2,}").unwrap());
        let mut out = String::new();
        for d in &entry.definitions {
            let gloss = match d["type"].as_str() {
                Some("structured-content") => SPACES
                    .replace_all(self.node(&d["content"]).trim(), " ")
                    .into_owned(),
                Some("image") => image(d),
                Some("text") => plain(d["text"].as_str().unwrap_or_default().trim()),
                _ => plain(d.as_str().unwrap_or_default().trim()),
            };
            if !gloss.is_empty() {
                write!(out, "<div>{gloss}</div>").unwrap();
            }
        }
        out
    }
}

fn safe(value: &str) -> bool {
    !value.contains([';', ':', '{', '}', '\\', '<', '>', '"', '/', '@'])
        && !value.to_ascii_lowercase().contains("url(")
}

fn image(node: &Value) -> String {
    if let Some(uri) = node["path"]
        .as_str()
        .filter(|s| crate::media::URI.is_match(s))
    {
        let mut out = format!(r#"<img src="{uri}""#);
        if let (Some(w), Some(h)) = (
            node["width"].as_u64().filter(|&v| v > 0),
            node["height"].as_u64().filter(|&v| v > 0),
        ) {
            let scale = (320. / w as f64).min(1.);
            write!(
                out,
                r#" width="{}" height="{}""#,
                w.min(320),
                (h as f64 * scale).round_ties_even()
            )
            .unwrap();
        }
        out.push('>');
        return out;
    }
    ["alt", "title"]
        .iter()
        .find_map(|k| node[*k].as_str().filter(|s| !s.is_empty()))
        .map(|s| format!("<i>{}</i>", plain(s)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_content_cannot_embed_external_resources() {
        let html=Gloss::default().node(&json!([
            {"tag":"script","content":"<script>"},
            {"tag":"img","path":"https://example.org/a.png","alt":"<missing>"},
            {"tag":"a","href":"https://example.org/","content":"label"},
            {"tag":"span","style":{"color":"red;background:url(https://example.org/)","fontWeight":"bold"},"content":"ok"}
        ]));
        assert_eq!(
            html,
            r#"&lt;script&gt;<i>&lt;missing&gt;</i>label<span style="font-weight:bold">ok</span>"#
        );
    }
}
