PRAGMA foreign_keys=ON;
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS encounters(
    id INTEGER PRIMARY KEY, timestamp REAL NOT NULL, language TEXT NOT NULL,
    form TEXT NOT NULL, context TEXT NOT NULL, start INTEGER, end INTEGER);
CREATE INDEX IF NOT EXISTS recent ON encounters(timestamp DESC, id DESC);
CREATE TABLE IF NOT EXISTS words(
    id INTEGER PRIMARY KEY, language TEXT, headword TEXT, reading TEXT,
    UNIQUE(language, headword, reading));
CREATE TABLE IF NOT EXISTS encounter_words(
    encounter INTEGER REFERENCES encounters ON DELETE CASCADE,
    word INTEGER REFERENCES words ON DELETE CASCADE, position INTEGER,
    PRIMARY KEY(encounter, word));
CREATE INDEX IF NOT EXISTS word_encounters ON encounter_words(word, encounter);
CREATE TABLE IF NOT EXISTS texts(
    id INTEGER PRIMARY KEY, encounter INTEGER REFERENCES encounters ON DELETE CASCADE,
    word INTEGER REFERENCES words ON DELETE CASCADE,
    kind TEXT, source TEXT DEFAULT '', value TEXT, folded TEXT);
CREATE INDEX IF NOT EXISTS encounter_texts ON texts(encounter);
CREATE INDEX IF NOT EXISTS word_texts ON texts(word);
CREATE TABLE IF NOT EXISTS grams(
    gram TEXT, text INTEGER REFERENCES texts ON DELETE CASCADE,
    PRIMARY KEY(gram, text)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS text_grams ON grams(text);
