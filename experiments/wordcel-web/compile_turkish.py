"""Compile Zeyrek's lexicon and suffix graph into offline Rust runtime data."""
import argparse
import gzip
from importlib.metadata import version
import json
from pathlib import Path

from parity.reference import use_reference

use_reference()
from wordcel.language import _zeyrek as reference
from wordcel.language.turkish_ranking import read_counts
from zeyrek.attributes import PhoneticAttribute as P
from zeyrek import MorphAnalyzer


class Table:
    def __init__(self):
        self.ids = {}
        self.rows = []

    def add(self, key):
        if key not in self.ids:
            self.ids[key] = len(self.rows)
            self.rows.append(key)
        return self.ids[key]


def condition(c, states):
    kind = type(c).__name__
    if c is None:
        return "Always"
    if kind == "CombinedCondition":
        return {c.operator: [condition(child, states) for child in c.conditions]}
    if kind == "NotCondition":
        return {"Not": condition(c.condition, states)}
    if kind in {"HasTail", "HasAnySuffixSurface", "NoSurfaceAfterDerivation", "HasDerivation"}:
        return kind
    fields = {
        "HasRootAttribute": ("attribute", lambda v: v.name),
        "HasPhoneticAttribute": ("attribute", lambda v: 1 << v.value),
        "DictionaryItemIs": ("dict_item", lambda v: v.id_ if v else None),
        "DictionaryItemIsAny": ("items", lambda v: [i.id_ for i in v]),
        "SecondaryPosIs": ("pos", lambda v: v.value),
        "RootSurfaceIs": ("surface", str), "RootSurfaceIsAny": ("surfaces", list),
        "PreviousStateIs": ("state", states.add), "PreviousStateIsNot": ("state", states.add),
        "LastDerivationIs": ("state", states.add),
        "PreviousMorphemeIs": ("morpheme", lambda v: v.id_),
    }
    if kind in {"LastDerivationIsAny", "CurrentGroupContainsAny", "PreviousGroupContains", "PreviousStateIsAny"}:
        return {kind: [states.add(s) for s in c.states]}
    if kind in {"HasTailSequence", "ContainsMorphemeSequence", "PreviousMorphemeIsAny",
                "PreviousGroupContainsMorpheme", "ContainsMorpheme"}:
        return {kind: [m.id_ for m in c.morphemes]}
    field, encode = fields[kind]
    return {kind: encode(getattr(c, field))}


def compile_graph(counts, counts_file):
    if version("zeyrek") != "0.1.3":
        raise ValueError("Install zeyrek==0.1.3 to compile Turkish analysis data.")
    reference._uncached_phonetics()
    analyzer = MorphAnalyzer(lexicon=reference._ordered_lexicon())
    analyzer.analyzer = reference._DeterministicAnalyzer(analyzer.morphotactics)
    if counts is None:
        owner = reference.TurkishAnalyzer.__new__(reference.TurkishAnalyzer)
        owner._zeyrek = analyzer
        counts = owner._family_counts()
        from wordcel.language.turkish_ranking import write_counts
        write_counts(counts_file, counts)
    items, states, phonetics, templates = Table(), Table(), Table(), Table()
    patterns = {}
    stems = {}
    index = analyzer.analyzer.stem_transitions
    for surface in sorted(set(index.single_stems) | set(index.multi_stems)):
        stems[surface] = [(items.add(t.dict_item), states.add(t.to_), phonetics.add(frozenset(t.attrs)))
                          for t in sorted(index.transitions_from_stem(surface), key=lambda t: (t.dict_item.id_, t.to_.id_))]
    nodes = []
    for state in states.rows:
        edges = []
        for edge in state.outgoing:
            template = edge.surface_template
            patterns[template] = edge
            edges.append((states.add(edge.to_), templates.add(template), condition(edge.condition, states)))
        m = state.morpheme
        nodes.append(dict(morpheme=m.id_, name=m.name, derivational=m.derivational, terminal=state.terminal,
                          derivative=state.derivative, pos_root=state.pos_root, edges=edges))
    # A suffix can produce a different next phonetic state at the end of the word.
    # Compile both paths using Wordcel's fixed, suffix-internal harmony rules.
    harmony = []
    for attrs in phonetics.rows:
        forms = []
        for template in templates.rows:
            edge = patterns[template]
            try:
                surface = reference._generate_surface(edge, attrs)
            except ValueError:
                forms.append(None)
                continue
            def successor(final):
                if not template:
                    return phonetics.add(attrs)
                new = set(attrs if final else reference._phonetics(surface, attrs))
                new.discard(P.CannotTerminate)
                token = edge.last_template_token.type_
                if token == "LAST_VOICED":
                    new.add(P.ExpectsConsonant)
                elif token == "LAST_NOT_VOICED":
                    new.update((P.ExpectsVowel, P.CannotTerminate))
                return phonetics.add(frozenset(new))
            forms.append((surface, successor(False), successor(True)))
        harmony.append(dict(mask=sum(1 << a.value for a in attrs), terminal=P.CannotTerminate not in attrs, forms=forms))
    lexicon = [dict(id=i.id_, lemma=i.lemma, primary=i.primary_pos.value, secondary=reference._secondary(i),
                    attributes=sorted(a.name for a in i.attributes), family=counts.get(i.id_, 0)) for i in items.rows]
    return dict(version=1, stems=stems, items=lexicon, states=nodes, harmony=harmony,
                nonempty=[bool(t) for t in templates.rows])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--counts", type=Path, help="Precomputed Wordcel family counts")
    args = parser.parse_args()
    counts = None
    if args.counts:
        counts = read_counts(args.counts)
        if counts is None:
            parser.error("Invalid family ranking file")
    graph = compile_graph(counts, args.counts or args.output.with_suffix(".counts.json"))
    args.output.parent.mkdir(parents=True, exist_ok=True)
    data = gzip.compress(json.dumps(graph, ensure_ascii=False, separators=(",", ":")).encode(), mtime=0)
    args.output.write_bytes(data)
    print(f"{len(graph['items'])} items, {len(graph['states'])} states, {len(graph['harmony'])} phonetic states, {len(data)} bytes")
