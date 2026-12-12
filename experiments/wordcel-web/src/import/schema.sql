PRAGMA journal_mode=OFF;
PRAGMA synchronous=OFF;
PRAGMA cache_size=-16384;
CREATE TABLE metadata(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE terms(id INTEGER PRIMARY KEY, term TEXT, reading TEXT,
    key TEXT, reading_key TEXT, folded TEXT, score REAL, rules TEXT, definitions TEXT);
CREATE TABLE forms(key TEXT, folded TEXT, target TEXT, labels TEXT, reading_key TEXT, rules TEXT);
CREATE TABLE frequencies(key TEXT, reading_key TEXT, rank REAL, label TEXT);
CREATE TABLE kanji(character TEXT PRIMARY KEY, data TEXT);
CREATE TABLE pitches(key TEXT, reading_key TEXT, reading TEXT, data TEXT);
CREATE VIRTUAL TABLE gloss_search USING fts5(gloss, content='');
