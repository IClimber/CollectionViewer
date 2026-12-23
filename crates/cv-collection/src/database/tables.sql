-- Таблиці схеми 4.

-- last_used_at: коли тег востаннє призначали файлам (мс Unix); NULL — ще ні.
CREATE TABLE IF NOT EXISTS tags (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    name         TEXT NOT NULL UNIQUE,
    last_used_at INTEGER
);

-- full_path: від кореня колекції, через «/». name: без блоку тегів.
-- faces_version: якою версією пошуку облич шукали обличчя у файлі; NULL — ще не шукали.
CREATE TABLE IF NOT EXISTS elements (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id   INTEGER,
    full_path   TEXT NOT NULL,
    name        TEXT NOT NULL,
    type        INTEGER NOT NULL,
    hash        CHAR(32),
    p_hash      INTEGER,
    faces_version INTEGER,

    UNIQUE (full_path),
    FOREIGN KEY (parent_id) REFERENCES elements(id) ON DELETE CASCADE
);

CREATE VIRTUAL TABLE IF NOT EXISTS elements_fts USING fts5(
    name,
    content='elements',
    content_rowid='id',
    tokenize='trigram'
);

CREATE TABLE IF NOT EXISTS elements_tags (
    element_id INTEGER NOT NULL,
    tag_id     INTEGER NOT NULL,

    PRIMARY KEY (element_id, tag_id),

    FOREIGN KEY (element_id) REFERENCES elements(id) ON DELETE CASCADE,
    FOREIGN KEY (tag_id)     REFERENCES tags(id)     ON DELETE CASCADE
) WITHOUT ROWID;

-- cover_face_id: обличчя, яке користувач обрав за обкладинку.
CREATE TABLE IF NOT EXISTS persons (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    name          TEXT,
    cover_face_id INTEGER,
    hidden        INTEGER NOT NULL DEFAULT 0,

    FOREIGN KEY (cover_face_id) REFERENCES faces(id) ON DELETE SET NULL
);

-- Рамка й точки — частки від розмірів фото; landmarks — 10 float32, vector — 128 float32.
-- id не повторюються (AUTOINCREMENT): за ними названо файли аватарок.
CREATE TABLE IF NOT EXISTS faces (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    element_id  INTEGER NOT NULL,
    x           REAL NOT NULL,
    y           REAL NOT NULL,
    width       REAL NOT NULL,
    height      REAL NOT NULL,
    landmarks   BLOB NOT NULL,
    score       REAL NOT NULL,
    size        INTEGER NOT NULL,
    vector      BLOB NOT NULL,
    person_id   INTEGER,
    assigned_by INTEGER NOT NULL DEFAULT 0,

    FOREIGN KEY (element_id) REFERENCES elements(id) ON DELETE CASCADE,
    FOREIGN KEY (person_id)  REFERENCES persons(id)  ON DELETE SET NULL
);

-- «Це не він»: групування більше не віддасть обличчя цій людині й не запропонує його.
CREATE TABLE IF NOT EXISTS face_rejections (
    face_id   INTEGER NOT NULL,
    person_id INTEGER NOT NULL,

    PRIMARY KEY (face_id, person_id),

    FOREIGN KEY (face_id)   REFERENCES faces(id)   ON DELETE CASCADE,
    FOREIGN KEY (person_id) REFERENCES persons(id) ON DELETE CASCADE
) WITHOUT ROWID;

-- Коли обличчя прибрали з людини (мс Unix). Рядок живе, лише поки обличчя без людини.
CREATE TABLE IF NOT EXISTS face_removals (
    face_id    INTEGER PRIMARY KEY,
    removed_at INTEGER NOT NULL,

    FOREIGN KEY (face_id) REFERENCES faces(id) ON DELETE CASCADE
);

-- Обличчя, знайдені після останнього групування: наступне групує лише їх.
CREATE TABLE IF NOT EXISTS faces_to_group (
    seq     INTEGER PRIMARY KEY AUTOINCREMENT,
    face_id INTEGER NOT NULL,

    FOREIGN KEY (face_id) REFERENCES faces(id) ON DELETE CASCADE
);

-- Для видалення облич: інакше кожне — перебір усієї таблиці.
CREATE INDEX IF NOT EXISTS idx_faces_to_group_face ON faces_to_group (face_id);

-- «Можливо, це теж він?»: схожі на людину з іменем, але не настільки, щоб приєднатись.
CREATE TABLE IF NOT EXISTS face_suggestions (
    person_id  INTEGER NOT NULL,
    face_id    INTEGER NOT NULL,
    similarity REAL NOT NULL,

    PRIMARY KEY (person_id, face_id),

    FOREIGN KEY (person_id) REFERENCES persons(id) ON DELETE CASCADE,
    FOREIGN KEY (face_id)   REFERENCES faces(id)   ON DELETE CASCADE
) WITHOUT ROWID;

-- Налаштування саме цієї колекції.
CREATE TABLE IF NOT EXISTS collection_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

-- Журнал: шляхи, які файлова операція op_id ось-ось змінить на диску. partly: крок може
-- змінити вміст теки частково. moved_to: куди переноситься елемент. replaced_id і
-- replaced_stamp: елемент, на місце якого стане інший файл, і розмір з часом його файла.
-- Те, що лишилось після збою, звіряється з диском при відкритті.
CREATE TABLE IF NOT EXISTS pending_changes (
    op_id          INTEGER NOT NULL,
    path           TEXT    NOT NULL,
    partly         INTEGER NOT NULL,
    moved_to       TEXT,
    replaced_id    INTEGER,
    replaced_stamp TEXT,
    PRIMARY KEY (op_id, path)
) WITHOUT ROWID;
