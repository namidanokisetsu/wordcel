CREATE INDEX term_key ON terms(key);
CREATE INDEX term_reading ON terms(reading_key);
CREATE INDEX term_folded ON terms(folded);
CREATE INDEX form_key ON forms(key);
CREATE INDEX form_reading_key ON forms(reading_key);
CREATE INDEX form_folded ON forms(folded);
CREATE INDEX frequency_key ON frequencies(key,reading_key);
CREATE INDEX pitch_key ON pitches(key,reading_key);
