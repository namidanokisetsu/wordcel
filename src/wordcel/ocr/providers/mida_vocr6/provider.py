"""Adapt Meikipop's mida + VOCR6 pipeline to Wordcel's lookup geometry."""
# SPDX-License-Identifier: GPL-3.0-or-later
# Based on rtr46/meikipop commits d1bbfd2d, c5ca5b1f and 91734954.
from concurrent.futures import ThreadPoolExecutor
import os
import re

from wordcel.ocr.interface import BoundingBox, Paragraph, Word
from wordcel.ocr.providers.postprocessing import group_lines_into_paragraphs
from . import models


JAPANESE = re.compile(r"[぀-ゟ゠-ヿ一-龯]")
THREADS = min(4, os.cpu_count() or 1)


class MidaVocr6:
    def __init__(self):
        if not models.ready():
            raise RuntimeError("Download the mida + VOCR6 models in Settings before scanning.")
        if models.needs_engine():
            from wordcel.optional_runtimes import require
            require(models.PROVIDER)

        import onnxruntime as ort
        from .mida_detector import MidaDetector
        from .vocr_onnx import CHARBOX_CAL, Recognizer

        detector, horizontal, vertical = (models.root() / model[0] for model in models.MODELS)
        self.detector = MidaDetector(detector, threads=THREADS)
        options = ort.SessionOptions()
        options.intra_op_num_threads = options.inter_op_num_threads = 1
        options.log_severity_level = 3
        options.add_session_config_entry("session.intra_op.allow_spinning", "0")
        self.recognizer = Recognizer(horizontal, options, cal=CHARBOX_CAL)
        self.vertical_recognizer = Recognizer(vertical, options)
        self.pool = ThreadPoolExecutor(max_workers=THREADS, thread_name_prefix="vocr6-line")

    def scan(self, image):
        import numpy as np
        from .line_crops import DEFAULT_H, DEFAULT_V, make_crops

        if not image.width or not image.height:
            return []
        rgb = np.asarray(image.convert("RGB"))
        crops = make_crops(self.detector.detect(rgb), DEFAULT_H, DEFAULT_V, image.width, image.height)
        lines = self.pool.map(lambda crop: self.read_line(rgb, crop), crops)
        return group_lines_into_paragraphs([line for line in lines if line is not None])

    __call__ = scan

    def close(self):
        self.pool.shutdown()

    def read_line(self, rgb, crop):
        from .line_crops import cell_boxes, crop_image
        from .vocr_onnx import grey_of, line_dark

        grey = grey_of(crop_image(rgb, crop))
        recognizer = self.vertical_recognizer if crop.vertical else self.recognizer
        characters = recognizer.read(grey, invert=line_dark(grey))
        text = "".join(character.text for character in characters)
        if not JAPANESE.search(text):
            return None

        image_height, image_width = rgb.shape[:2]

        def box(left, top, right, bottom):
            return BoundingBox((left + right) / (2 * image_width), (top + bottom) / (2 * image_height),
                               (right - left) / image_width, (bottom - top) / image_height)

        length = crop.height if crop.vertical else crop.width
        cells = [(c.x0, min(length, max(c.x1, c.x0 + 1))) for c in characters]
        words = [Word(character.text, "", box(*bounds))
                 for character, bounds in zip(characters, cell_boxes(crop, cells))]
        return Paragraph(text, words, box(*crop.box), crop.vertical)
