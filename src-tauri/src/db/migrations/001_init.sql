-- 初始 schema：引擎、模型、启动预设、全局设置、启动历史。

CREATE TABLE engines (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    name              TEXT    NOT NULL UNIQUE,
    executable        TEXT    NOT NULL,
    working_dir       TEXT    NOT NULL,
    interpreter       TEXT,
    env_json          TEXT    NOT NULL DEFAULT '{}',
    param_schema_json TEXT    NOT NULL DEFAULT '[]',
    created_at        TEXT    NOT NULL
);

CREATE TABLE models (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT    NOT NULL,
    path        TEXT    NOT NULL UNIQUE,
    size_bytes  INTEGER NOT NULL DEFAULT 0,
    format      TEXT    NOT NULL DEFAULT 'gguf',
    quant       TEXT,
    engine_kind TEXT,
    created_at  TEXT    NOT NULL
);

CREATE TABLE profiles (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT    NOT NULL UNIQUE,
    engine_id   INTEGER NOT NULL REFERENCES engines(id) ON DELETE CASCADE,
    model_id    INTEGER REFERENCES models(id) ON DELETE SET NULL,
    params_json TEXT    NOT NULL DEFAULT '{}',
    created_at  TEXT    NOT NULL
);

CREATE TABLE app_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE launch_history (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id INTEGER,
    engine_id  INTEGER,
    started_at TEXT    NOT NULL,
    ended_at   TEXT,
    exit_code  INTEGER,
    status     TEXT    NOT NULL
);

CREATE INDEX idx_profiles_engine ON profiles(engine_id);
CREATE INDEX idx_models_engine_kind ON models(engine_kind);
CREATE INDEX idx_launch_history_started ON launch_history(started_at DESC);
