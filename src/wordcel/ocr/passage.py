"""Clipboard text in screen reading order, retaining the recognized line breaks."""


def passage_text(paragraphs):
    blocks = [paragraph for paragraph in paragraphs if paragraph.full_text.strip()]
    vertical = bool(blocks) and all(paragraph.is_vertical for paragraph in blocks)
    if vertical:
        blocks.sort(key=lambda paragraph: (-paragraph.box.center_x, paragraph.box.center_y))
    else:
        blocks.sort(key=lambda paragraph: (paragraph.box.center_y - paragraph.box.height / 2,
                                           paragraph.box.center_x))
    return "\n".join(line.strip("\r\n") for block in blocks for line in (block.source_lines or (block.full_text,)))
