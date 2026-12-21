-- Індекси й тригери. elements_ai лежить у коді (INSERT_TRIGGER): на час багатьох вставок
-- його знімають і створюють знову.

CREATE INDEX IF NOT EXISTS idx_elements_parent_id   ON elements(parent_id);

CREATE INDEX IF NOT EXISTS idx_elements_hash        ON elements(hash);

CREATE INDEX IF NOT EXISTS idx_elements_tags_tag_id ON elements_tags(tag_id);

CREATE INDEX IF NOT EXISTS idx_faces_element_id      ON faces(element_id);

-- Список людей читає лише цей індекс: рядок обличчя з вектором у ~25 разів довший. Спершу
-- новий, потім видалити старий idx_faces_person_id: інакше новий ліг би в його розкидані сторінки.
CREATE INDEX IF NOT EXISTS idx_faces_person          ON faces(person_id, element_id, size, score);

DROP INDEX IF EXISTS idx_faces_person_id;

CREATE INDEX IF NOT EXISTS idx_persons_cover_face_id ON persons(cover_face_id);

CREATE INDEX IF NOT EXISTS idx_face_rejections_person_id ON face_rejections(person_id);

CREATE INDEX IF NOT EXISTS idx_face_suggestions_face_id  ON face_suggestions(face_id);

CREATE TRIGGER IF NOT EXISTS elements_ad AFTER DELETE ON elements BEGIN
    INSERT INTO elements_fts(elements_fts, rowid, name) VALUES('delete', old.id, old.name);
END;

-- Лише зміна імені зачіпає індекс назв: переписування full_path і parent_id його не чіпає.
CREATE TRIGGER IF NOT EXISTS elements_au AFTER UPDATE OF name ON elements BEGIN
    INSERT INTO elements_fts(elements_fts, rowid, name) VALUES('delete', old.id, old.name);
    INSERT INTO elements_fts(rowid, name) VALUES (new.id, new.name);
END;
