CREATE TABLE arabic_terms(alias TEXT, term_id INTEGER, PRIMARY KEY(alias,term_id)) WITHOUT ROWID;
CREATE TABLE arabic_forms(alias TEXT, form_id INTEGER, PRIMARY KEY(alias,form_id)) WITHOUT ROWID;
INSERT OR IGNORE INTO arabic_terms SELECT arabic_key(term),id FROM terms;
INSERT OR IGNORE INTO arabic_terms SELECT arabic_key(reading),id FROM terms WHERE reading<>'';
INSERT OR IGNORE INTO arabic_forms SELECT arabic_key(key),rowid FROM forms;
INSERT OR IGNORE INTO arabic_forms SELECT arabic_key(reading_key),rowid FROM forms WHERE reading_key<>'';
