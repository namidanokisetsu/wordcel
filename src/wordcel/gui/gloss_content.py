"""Shared definition normalization and structured rendering."""
from html import escape
import re
from urllib.parse import quote

from PyQt6.QtGui import QTextDocument

from wordcel.config.config import config
from wordcel.dictionary.structured_content import StructuredContentConverter
from wordcel.dictionary.parts_of_speech import is_tag, part_of_speech, tag_text
from wordcel.gui.action_icons import disclosure_html
from wordcel.gui.popup_style import surface_colors
from wordcel.gui.ruby import TAG_PREFIX, ruby_html


def sense_separator(border):
    # Qt sizes a rule's empty block from the parent font, leaving a full text line otherwise.
    return f'<div style="font-size:1px"><hr style="background-color:{border};margin:2px 0"></div>'


class _GlossConverter(StructuredContentConverter):
    """Prune structured previews before conversion, retaining lists and emphasis."""
    _tag_labels = {
        "noun (common) (futsuumeishi)": "noun",
        "noun or participle which takes the aux. verb suru": "suru",
        "transitive verb": "transitive", "intransitive verb": "intransitive",
        "female given name or forename": "female name", "female given name": "female name",
        "male given name or forename": "male name", "male given name": "male name",
        "given name or forename, gender not specified": "given name",
        "family or surname": "surname", "place name": "place",
        "adjective (keiyoushi)": "i-adjective",
        "adjectival nouns or quasi-adjectives (keiyodoshi)": "na-adjective",
        "adverb (fukushi)": "adverb", "expressions (phrases, clauses, etc.)": "expression",
        "other surface forms and readings": "forms", "unclassified": "unclassified",
    }

    _is_tag = staticmethod(is_tag)
    _sense_marker = "<!--sense-start-->"
    _verb_details = {"vt": "transitive", "vi": "intransitive", "transitive verb": "transitive",
                     "intransitive verb": "intransitive"}

    def _tags_to_html(self, nodes, *, entry=False):
        labels, descriptions, parts, part_descriptions = [], [], [], []
        separator = ""
        for node in nodes:
            pos = part_of_speech(node)
            detail = self._verb_details.get(tag_text(node).strip().casefold(), "")
            if pos and detail and self.language != "ja" and not entry:
                if self.grammar:
                    labels.append(detail)
                    descriptions.append(node.get("title") or detail + " verb")
                continue
            if pos and not self.parts_of_speech:
                parts.append(pos)
                continue
            if pos:
                parts.append(pos)
            if not self.grammar and not pos:
                continue
            mark_sense, self._mark_sense = self._mark_sense, False
            html = super()._node_to_html(node.get("content"))
            self._mark_sense = mark_sense
            document = QTextDocument()
            document.setHtml(html)
            description = document.toPlainText().strip()
            if description:
                descriptions.append(description)
                if pos:
                    part_descriptions.append(description)
                    if self.language != "ja" and not detail:
                        continue
                if not re.fullmatch(r"JMdict Sense #\d+", description, re.IGNORECASE):
                    labels.append((detail or self._tag_labels.get(description, description)) if self.grammar else pos)
        heading = ""
        if parts and not self.parts_of_speech:
            current = tuple(dict.fromkeys(parts))
            if self._previous_parts and current != self._previous_parts:
                separator = sense_separator(self.colors["border"])
            self._previous_parts = current
        if self.language != "ja" and parts and self.parts_of_speech:
            description = " · ".join(dict.fromkeys(part_descriptions))
            heading = (f'<p class="part-of-speech"><a href="{TAG_PREFIX}{quote(description, safe="")}" '
                       f'style="color:{self.colors["muted"]};text-decoration:none">'
                       + '<small>' + escape(" · ".join(dict.fromkeys(parts)).capitalize()) + '</small></a></p>')
            if not self.grammar:
                labels = []
        if not labels:
            return separator + heading
        description = " · ".join(dict.fromkeys(descriptions))
        label = " · ".join(dict.fromkeys(labels))
        classes = "metadata grammar-label" if self.web else "metadata"
        return separator + heading + (f'<div class="{classes}"><a href="{TAG_PREFIX}{quote(description, safe="")}" '
                f'style="color:{self.colors["muted"]};text-decoration:none">'
                f'<small>[{escape(label)}]</small></a></div>')

    def __init__(self, expanded=False, limit=360, preview=False, generic_source=False, term="",
                 details_expanded=(), detail_prefix="", definitions=(), definition_furigana=False, preview_definitions=3,
                 grammar=True, hidden_sections=(), compact=None, language="ja", parts_of_speech=True,
                 inline_unnamed_details=False, web=False):
        super().__init__()
        self.preview_definitions = preview_definitions
        self.definition_furigana = definition_furigana
        self.grammar = grammar
        self.parts_of_speech = parts_of_speech
        self._previous_parts = ()
        self.language = language
        self.hidden_sections = hidden_sections
        self.inline_unnamed_details = inline_unnamed_details
        self.web = web
        self.colors = surface_colors(config.color_background, config.color_foreground)
        self.expanded = expanded
        self.preview = preview
        self.compact = preview if compact is None else compact
        self.generic_source = generic_source
        self.term = term
        self.first_source = ""
        self._preview_source_complete = False
        self.remaining = limit
        self.clipped = False
        self.supplements = []
        self.sense_count = 0
        self._group_sense_start = 0
        self._sense_depth = 0
        self._mark_sense = False
        self.details_expanded = details_expanded
        self._detail_keys = {}
        def index_details(node):
            if isinstance(node, (list, tuple)):
                for child in node:
                    index_details(child)
            elif isinstance(node, dict):
                if node.get("tag") == "details":
                    self._detail_keys[id(node)] = f"{detail_prefix}:{len(self._detail_keys)}"
                index_details(node.get("content"))
        index_details(definitions)

    @staticmethod
    def _sense_items(node):
        if not isinstance(node, dict):
            return None
        data = node.get("data", {})
        kind = data.get("content", "") if isinstance(data, dict) else ""
        content = node.get("content")
        if kind in ("glossary", "infoGlossary", "sense-group", "sense-groups"):
            return None
        if node.get("tag") in ("ol", "ul"):
            return content if isinstance(content, list) else [content]
        if not isinstance(content, list) or not content:
            return None
        if all(isinstance(child, dict) and isinstance(child.get("data"), dict)
               and "meaning" in child["data"] for child in content):
            return content
        if all(isinstance(child, dict) and child.get("tag") == "div"
               and isinstance(child.get("content"), list) and child["content"]
               and isinstance(child["content"][0], str)
               and re.match(r"\d+\.\s", child["content"][0]) for child in content):
            return content
        return None

    def _has_senses(self, node):
        if isinstance(node, (list, tuple)):
            return any(self._has_senses(child) for child in node)
        if not isinstance(node, dict) or node.get("tag") == "details":
            return False
        data = node.get("data", {})
        kind = data.get("content", "") if isinstance(data, dict) else ""
        semantic_kind = re.sub(r"[-_]", "", kind).lower()
        if (semantic_kind.startswith(("relatedword", "synonym", "antonym")) or "example" in semantic_kind
                or semantic_kind in ("extrainfo", "forms", "infoglossary", "references")):
            return False
        return (kind == "sense" or self._sense_items(node) is not None
                or self._has_senses(node.get("content")))

    def _render_sense(self, node, *, mark=False):
        if self.preview_definitions and self.sense_count >= self.preview_definitions:
            self.clipped = True
            return ""
        self._sense_depth += 1
        self._mark_sense = mark
        try:
            html = self._node_to_html(node)
        finally:
            self._mark_sense = False
            self._sense_depth -= 1
        if not (re.sub(r"<[^>]*>", "", html).strip() or '<img ' in html):
            return ""
        gap = round(config.font_size_definitions * .25) if self.sense_count > self._group_sense_start else 0
        self.sense_count += 1
        return f'<div style="margin-top:{gap}px;margin-bottom:0">{html}</div>' if self.compact else html

    def _details_to_html(self, node):
        from wordcel.dictionary.wiktionary_sections import section_kind
        section = section_kind(node)
        if section in self.hidden_sections:
            return ""
        if self.compact:
            self.clipped = True
            return ""
        key = self._detail_keys[id(node)]
        children = node.get("content", [])
        children = children if isinstance(children, list) else [children]
        summary = next((child for child in children if isinstance(child, dict)
                        and child.get("tag") == "summary"), None)
        opened = key in self.details_expanded
        expanded, remaining = self.expanded, self.remaining
        self.expanded, self.remaining = True, None
        try:
            label = (self._node_to_html(summary.get("content")) if summary else "") or "More"
            inline = ((section == "examples" and not self.preview and self.language != "ja")
                      or (self.inline_unnamed_details and label.strip().casefold() == "more"))
            body = self._node_to_html([child for child in children if child is not summary]) if opened or inline or self.web else ""
        finally:
            self.expanded, self.remaining = expanded, remaining
        muted = self.colors["muted"]
        if body and section:
            body = f'<div style="color:{muted}">{body}</div>'
        if inline:
            return f'<div class="example">{body}</div>' if self.web and section == "examples" else body
        if self.web:
            kind = ' class="grammar"' if section == "grammar" else ' class="example"' if section == "examples" else ""
            return f'<details{kind}><summary><small>{label}</small></summary>{body}</details>'
        return (f'<div><a name="details-{key}"></a><a href="details:{key}" '
                f'title="{"Collapse" if opened else "Expand"}" style="color:{muted}"><small>'
                f'{disclosure_html(opened, muted, round(config.font_size_definitions * .6))} '
                f'{label}</small></a></div>{body}')

    def _flat_gloss_list(self, items, prefix=""):
        rows = []
        number = 0
        for item in items:
            if not isinstance(item, dict) or item.get("tag") != "li":
                rows.append(self._node_to_html(item))
                continue
            number += 1
            label = f"{prefix}{number}."
            content = item.get("content")
            children = content if isinstance(content, list) else [content]
            row, group = [], []
            self._mark_sense = True
            for child in children:
                if (isinstance(child, dict) and child.get("tag") in ("ul", "ol")
                        and not child.get("data") and isinstance(child.get("content"), list)):
                    row.append(self._node_to_html(group))
                    group = []
                    row.append(self._flat_gloss_list(child["content"], label))
                else:
                    group.append(child)
            row.append(self._node_to_html(group))
            self._mark_sense = False
            marker = f'<span style="color:{self.colors["muted"]}">{label}</span> '
            rows.append('<div>' + "".join(row).replace(self._sense_marker, marker, 1) + '</div>')
        return '<div class="gloss-list">' + "".join(rows) + '</div>'

    def _ruby_to_html(self, content):
        parts, base = [], []
        nodes = content if isinstance(content, list) else [content]
        for child in nodes:
            tag = child.get("tag") if isinstance(child, dict) else None
            if tag == "rp":
                continue
            if tag == "rt":
                reading = self._node_to_html(child.get("content"))
                text = "".join(base)
                parts.append((ruby_html(text, reading, web=self.web) if self.definition_furigana else
                              f'{text} [{reading}]') if text and reading else text)
                base = []
            else:
                base.append(self._node_to_html(child))
        return "".join(parts + base)

    def _node_to_html(self, node):
        if self._preview_source_complete:
            return ""
        if isinstance(node, str):
            node = re.sub(r"\n[ \t]*\n+", "\n", node)
            if not self.expanded and self.remaining is not None:
                text = node[:self.remaining]
                self.remaining -= len(text)
                if len(text) < len(node):
                    self.clipped = True
                    text += "…" if text else ""
                node = text
            if not node.strip():
                return node
            html = super()._node_to_html(node).replace('\n', '<br>')
            if self._mark_sense:
                self._mark_sense = False
                return self._sense_marker + html
            return html
        if isinstance(node, list):
            parts = []
            index = 0
            while index < len(node):
                child = node[index]
                if not self.expanded and self.remaining is not None and self.remaining <= 0:
                    self.clipped = True
                    break
                tags = []
                while index < len(node) and self._is_tag(node[index]):
                    tags.append(node[index])
                    index += 1
                if tags:
                    parts.append(self._tags_to_html(tags))
                elif (self.compact and self.language != "ja" and not self._sense_depth
                      and self._is_sense_node(child)):
                    end = index + 1
                    while end < len(node) and self._is_sense_node(node[end]):
                        end += 1
                    parts.append(self._node_to_html({"tag": "ol", "content": node[index:end]}))
                    index = end
                else:
                    parts.append(self._node_to_html(child))
                    index += 1
            return "".join(parts)
        if isinstance(node, dict):
            if self._is_tag(node):
                return self._tags_to_html((node,))
            tag = node.get("tag")
            data = node.get("data")
            if (tag in ("span", "ruby") and not node.get("style") and not node.get("dir")
                    and (not isinstance(data, dict) or not (data.get("class") or data.get("content")))):
                return (self._ruby_to_html(node.get("content")) if tag == "ruby"
                        else self._node_to_html(node.get("content")))
            if node.get("tag") == "details":
                return self._details_to_html(node)
            if self._mark_sense and node.get("tag") == "img":
                self._mark_sense = False
                return self._sense_marker + super()._node_to_html(node)
            node = dict(node)
            tag, content = node.get("tag", ""), node.get("content")
            data = node.get("data", {})
            kind = str(data.get("content", "")) if isinstance(data, dict) else ""
            semantic_kind = re.sub(r"[-_]", "", kind).lower()
            if (self.compact and self._sense_depth and tag in ("ol", "ul")
                    and kind not in ("glossary", "infoGlossary")):
                self.clipped = True
                return ""
            if kind == "form-notation":
                description = str(data.get("description", ""))
                return (f'<a href="{TAG_PREFIX}{quote(description, safe="")}" '
                        f'style="color:{self.colors["muted"]};text-decoration:none">'
                        f'{self._node_to_html(content)}</a>')
            if kind == "backlink" or semantic_kind == "formslabel":
                return ""
            if semantic_kind in ("forms", "formstable", "formslist"):
                self.clipped = True
                if not self.compact:
                    supplement = dict(node, data={})
                    self.supplements.append(("Forms", self._node_to_html(supplement)))
                return ""
            if semantic_kind == "attribution":
                return ""
            if self.compact and (semantic_kind in ("explanation", "extrainfo", "preamble", "sensenumber",
                                                    "relatedwords", "synonyms", "antonyms", "references")
                                 or semantic_kind.startswith(("relatedword", "synonym", "antonym"))
                                 or "example" in semantic_kind):
                self.clipped = True
                return ""
            if semantic_kind == "references" or semantic_kind.startswith(("relatedword", "synonym", "antonym")):
                self._sense_depth += 1
                try:
                    body = self._node_to_html(dict(node, data={}))
                finally:
                    self._sense_depth -= 1
                label = {"synonyms": "Synonyms", "antonyms": "Antonyms"}.get(semantic_kind)
                if label:
                    body = f'<p class="source"><small>{label}</small></p>' + body
                return f'<div style="color:{self.colors["muted"]}">{body}</div>' if body else ""
            if kind == "section-heading":
                if self.compact:
                    return ""
                return f'<p class="source" style="margin:6px 0 2px">{self._node_to_html(content)}</p>'
            style = node.get("style", {})
            style = style if isinstance(style, dict) else {}
            heading_text = content[0] if isinstance(content, list) and len(content) == 1 else content
            # Turkdict repeats the headword for each homonym inside a source.
            # The shared lexical heading already identifies these sense groups.
            if (self.language == "tr" and tag == "div" and heading_text == self.term
                    and style.get("fontWeight") == "bold" and style.get("marginTop") == "0.3em"):
                return ""
            source_heading = (isinstance(heading_text, str) and heading_text.strip() in
                              ("Tureng", "Wiktionary", "TDK", "KeNet", "Etymology")
                              and (tag in ("b", "strong") or style.get("fontWeight") in ("bold", "700")))
            if source_heading and self.generic_source:
                if not self.first_source:
                    self.first_source = heading_text.strip()
                    return ""
                if self.compact:
                    self._preview_source_complete = True
                    self.clipped = True
                    return ""
                return f'<p class="source"><small>{escape(heading_text.strip())}</small></p>'
            # Turkdict's exporter retains this presentation signature for
            # examples, translations and sense context, but no CSS class name.
            turkdict_example = (tag == "div" and style.get("fontSize") == "0.9em"
                                and style.get("marginTop") == "0.1em")
            if self.compact and turkdict_example:
                self.clipped = True
                return ""
            if (not self.preview and self.language != "ja" and kind == "glosses"
                    and tag == "ol" and isinstance(content, list)):
                return self._flat_gloss_list(content)
            if self.preview and not self._sense_depth:
                if kind == "sense":
                    return self._render_sense(node)
                senses = self._sense_items(node)
                if senses is not None:
                    parts = []
                    number_senses = self.compact and self.language != "ja" and tag != "ul"
                    for child in senses:
                        if not child or isinstance(child, str) and not child.strip():
                            continue
                        if self.compact and isinstance(child, dict):
                            child = dict(child, tag="div")
                            if tag not in ("ol", "ul") and isinstance(child.get("content"), list):
                                children = child["content"]
                                if children and isinstance(children[0], str):
                                    child["content"] = [re.sub(r"^\d+\.\s+", "", children[0]), *children[1:]]
                        rendered = self._render_sense(child, mark=number_senses)
                        if rendered:
                            parts.append(rendered)
                    if number_senses:
                        # Inline markers leave continuation lines at the preview's original margin.
                        for index, part in enumerate(parts):
                            marker = (f'<span style="color:{self.colors["muted"]};font-size:'
                                      f'{round(config.font_size_definitions * .85)}px">{index + 1}.</span> '
                                      if len(parts) > 1 else "")
                            parts[index] = part.replace(self._sense_marker, marker, 1)
                    wrapper = tag if not self.compact and tag in ("ol", "ul") else "div"
                    return f'<{wrapper}>' + "".join(parts) + f'</{wrapper}>'
            if kind == "glossary":
                children = node.get("content")
                children = children if isinstance(children, list) else [children]
                return "; ".join(filter(None, (self._node_to_html(
                    child.get("content") if isinstance(child, dict) and child.get("tag") == "li" else child)
                    for child in children)))
            source_class = data.get("class", "") if isinstance(data, dict) else ""
            if source_class == "tag" or kind == "tag":
                return self._tags_to_html((node,))
            if kind == "tags":
                return self._node_to_html(content)
            if tag in ("td", "th"):
                labels = {"form-pri": "common", "form-valid": "valid", "form-rare": "rare",
                          "form-out": "obsolete", "form-irr": "irregular"}
                if source_class in labels:
                    node["content"] = labels[source_class]
            if kind in ("sense-groups", "sense-group"):
                tag = node["tag"] = "div"
            if kind == "sense-group" and isinstance(content, list):
                # Keep leading POS tags beside the first sense, not on an empty-height line.
                children = list(content)
                for index, child in enumerate(children):
                    if not isinstance(child, dict):
                        break
                    child_data = child.get("data", {})
                    if not isinstance(child_data, dict):
                        break
                    if child_data.get("content") == "sense" and index:
                        children[index] = dict(child, tag="span")
                        break
                    if child_data.get("class") != "tag" and child_data.get("content") != "tag":
                        break
                node["content"] = children
            # Keep a small, safe subset of typography. Dictionary CSS must not
            # inject attributes, override the theme or stretch the popup.
            if self.compact and tag == "ol":
                tag = node["tag"] = "div"
                children = node.get("content")
                children = children if isinstance(children, list) else [children]
                node["content"] = [dict(child, tag="div")
                                   if isinstance(child, dict) and child.get("tag") == "li" else child
                                   for child in children]
            safe_style = {}
            for name, values in (("fontStyle", ("italic", "normal")),
                                 ("fontWeight", ("bold", "normal", "400", "700"))):
                if style.get(name) in values:
                    safe_style[name] = style[name]
            if kind in ("bold-text", "example-keyword"):
                safe_style["fontWeight"] = "bold"
            if tag in ("td", "th"):
                safe_style.update(borderStyle="solid", borderWidth="1px", borderColor=self.colors["border"],
                                  padding="4px", color=config.color_foreground)
                if tag == "th":
                    safe_style["backgroundColor"] = self.colors["hover"]
            if turkdict_example or "example" in semantic_kind or semantic_kind in ("grammar", "etymology", "extrainfo"):
                safe_style["color"] = self.colors["muted"]
            size = style.get("fontSize", "")
            if isinstance(size, str) and re.fullmatch(r"0?\.[7-9]em", size):
                safe_style["fontSize"] = size
            if tag in ("div", "p", "details", "summary"):
                node["tag"] = "div"
                safe_style.update(marginTop="1px", marginBottom="1px")
            node["style"] = safe_style
            # No source-controlled attributes reach the converter.
            node["data"] = {}
            body = super()._node_to_html(node)
            if self.web:
                if turkdict_example or "example" in semantic_kind:
                    return f'<span class="example">{body}</span>' if tag == "span" else f'<div class="example">{body}</div>'
                if semantic_kind == "grammar":
                    return f'<div class="grammar">{body}</div>'
            return body
        return super()._node_to_html(node)

    @staticmethod
    def _is_sense_node(node):
        return (isinstance(node, dict) and isinstance(node.get("data"), dict)
                and node["data"].get("content") == "sense")

    def glosses(self, definitions):
        if self.language != "ja":
            self._previous_parts = ()
            self._group_sense_start = self.sense_count
        parts = []
        for definition in definitions:
            if isinstance(definition, str):
                content = definition.strip()
            elif isinstance(definition, dict) and definition.get("type") == "image":
                content = dict(definition, tag="img")
            elif isinstance(definition, dict) and definition.get("type") in ("text", "structured-content"):
                content = definition.get("text" if definition["type"] == "text" else "content")
            else:
                continue
            previous_count = self.sense_count
            grouped = self.preview and self._has_senses(content)
            data = content.get("data", {}) if isinstance(content, dict) else {}
            kind = re.sub(r"[-_]", "", str(data.get("content", ""))).lower() if isinstance(data, dict) else ""
            extra = kind == "references" or kind.startswith(("relatedword", "synonym", "antonym", "forms"))
            rendered = (self._render_sense(content) if self.preview and not grouped and not extra
                        else self._node_to_html(content))
            if self.preview and grouped and self.sense_count == previous_count:
                continue
            if rendered and (re.sub(r"<[^>]*>", "", rendered).strip() or '<img ' in rendered):
                parts.append(rendered)
        return parts


def _section(label, content):
    kind = {"Meaning": "glosses", "意味": "glosses", "Explanation": "explanation",
            "解説": "explanation", "Example sentences": "examples"}.get(label, "extra-info")
    return {"tag": "div", "data": {"content": kind}, "content": [
        {"tag": "div", "data": {"content": "section-heading"}, "content": label},
        {"tag": "div", "content": content}]}


def normalize_definitions(definitions, source):
    from wordcel.dictionary.semantic_content import annotate_jmdict_form, normalize_content
    definitions = tuple(normalize_content(definition) for definition in definitions)
    first = definitions[0] if definitions else None
    content = first.get("content") if isinstance(first, dict) else None
    if (isinstance(content, list) and content and _GlossConverter._is_tag(content[0])
            and content[0].get("content") == "other surface forms and readings"):
        # JMdict exports alternative spellings as a separate record, not senses.
        children = [{"tag": "div", "content": [annotate_jmdict_form(child) if isinstance(child, str) else child
                                                for child in content[1:] if not isinstance(child, str) or child.strip()]}]
        for definition in definitions[1:]:
            body = (definition.get("content", definition.get("text", ""))
                    if isinstance(definition, dict) else definition)
            children.append({"tag": "div", "content": annotate_jmdict_form(body) if isinstance(body, str) else body})
        return ({"type": "structured-content", "content": {
            "tag": "div", "data": {"content": "forms"}, "content": children}},)
    result = []
    for definition in definitions:
        if isinstance(definition, str):
            senses = _numbered_text_senses(definition)
            if senses:
                result.extend(senses)
                continue
        if source == "Bunpro Dictionary" and isinstance(definition, dict):
            content = definition.get("content")
            if definition.get("type") == "structured-content" and isinstance(content, list):
                if content and all(isinstance(child, dict) and child.get("tag") == "a" for child in content):
                    result.append({"type": "structured-content", "content": {
                        "tag": "div", "data": {"content": "attribution"}, "content": content}})
                    continue
                sections, label, children = [], None, []
                for child in content:
                    heading = re.fullmatch(r"【\s*(.*?)\s*】", child) if isinstance(child, str) else None
                    if heading:
                        if label is not None:
                            sections.append(_section(label, children))
                        elif children:
                            sections.extend(children)
                        label, children = heading[1], []
                    else:
                        children.append(child)
                if label is not None:
                    sections.append(_section(label, children))
                    definition = {"type": "structured-content", "content": sections}
        elif source.startswith("日本語文法辞典") and isinstance(definition, str):
            chunks = re.split(r"(?m)^\s*\[([^\]\n]+)\][ \t]*\n?", definition)
            if len(chunks) > 1:
                sections = [{"tag": "div", "data": {"content": "extra-info"}, "content": chunks[0].strip()}]
                sections.extend(_section(chunks[i], chunks[i + 1].strip())
                                for i in range(1, len(chunks) - 1, 2))
                definition = {"type": "structured-content", "content": sections}
        result.append(definition)
    return tuple(result)


def _numbered_text_senses(text):
    # Some exports, including Wordset, pack numbered POS-marked senses into one string.
    headings = list(re.finditer(r"(?m)^[ \t]*(\d+)\. pos: ([^\r\n]+)\r?\n", text))
    if (not headings or text[:headings[0].start()].strip()
            or [int(match[1]) for match in headings] != list(range(1, len(headings) + 1))):
        return ()
    senses = []
    for index, heading in enumerate(headings):
        end = headings[index + 1].start() if index + 1 < len(headings) else len(text)
        lines = [line.strip() for line in text[heading.end():end].splitlines() if line.strip()]
        if not lines or lines[0].startswith(("ex:", "syn:")):
            return ()
        content = [{"tag": "span", "data": {"class": "tag"}, "content": heading[2].strip()}]
        for line in lines:
            if line.startswith("ex:"):
                content.append({"tag": "div", "data": {"content": "examples"},
                                "style": {"fontStyle": "italic"}, "content": line[3:].strip()})
            elif line.startswith("syn:"):
                content.append({"tag": "div", "data": {"content": "extra-info"},
                                "content": "Synonyms: " + line[4:].strip()})
            else:
                content.append({"tag": "div", "content": line})
        senses.append({"type": "structured-content", "content": content})
    return tuple(senses)
