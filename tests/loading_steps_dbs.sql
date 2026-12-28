-- repair
CREATE TABLE vehicles (id   INTEGER PRIMARY KEY NOT NULL,wx    INTEGER,wy    INTEGER,x    FLOAT,y    FLOAT,inMeta BOOLEAN NULL DEFAULT FALSE,worldversion    INTEGER,data BLOB);
CREATE INDEX ivwx ON vehicles (wx);
CREATE INDEX ivwy ON vehicles (wy);
INSERT INTO vehicles VALUES (1, 1000, 1200, 8003.5, 9601.25, 0, 253, x'0102');
INSERT INTO vehicles VALUES (2, 1000, 1200, 8011.5, 9601.25, 0, 253, x'0102');
INSERT INTO vehicles VALUES (3, 0, 0, -0.5, -8.0, 1, 253, x'0102');
INSERT INTO vehicles VALUES (4, -1, -2, -0.5, -8.5, 1, 253, x'0102');
INSERT INTO vehicles VALUES (9, 5, 6, 9e999, 48.0, 0, 253, x'0102');
INSERT INTO vehicles VALUES (12, 5, 6, 40.0, -9e999, 0, 253, x'0102');
INSERT INTO vehicles VALUES (20, 7, 7, NULL, NULL, NULL, NULL, NULL);
INSERT INTO vehicles VALUES (21, NULL, NULL, 3.0, 4.0, 0, 253, x'00');
INSERT INTO vehicles VALUES (22, 3, 'text', '24.5', 'abc', 0, 253, x'00');
INSERT INTO vehicles VALUES (23, 1.9, 0, 8.123456789, 7.9999999999, 0, 253, x'00');
INSERT INTO vehicles VALUES (2147483647, 1, 1, 1234567.875, 0.1, 0, 253, x'00');
-- older
CREATE TABLE vehicles (id   INTEGER PRIMARY KEY NOT NULL,wx    INTEGER,wy    INTEGER,x    FLOAT,y    FLOAT,worldversion    INTEGER,data BLOB);
INSERT INTO vehicles VALUES (7, 1, 2, 9.0, 17.0, 180, x'0102');
INSERT INTO vehicles VALUES (8, 1, 2, 17.0, 17.0, 180, x'0102');
-- other_case
CREATE TABLE vehicles (id INTEGER PRIMARY KEY NOT NULL, wx INTEGER, wy INTEGER, x FLOAT, y FLOAT, INMETA BOOLEAN, worldversion INTEGER, data BLOB);
INSERT INTO vehicles VALUES (5, 65535, 40000, 524280.0, 320000.0, 0, 253, x'00');
-- no_column
CREATE TABLE vehicles (id INTEGER PRIMARY KEY NOT NULL, wx INTEGER, wy INTEGER, x FLOAT, inMeta BOOLEAN, worldversion INTEGER, data BLOB);
INSERT INTO vehicles VALUES (5, 1, 1, 0.0, 0, 253, x'00');
-- no_table
CREATE TABLE localPlayers (id INTEGER PRIMARY KEY NOT NULL);
-- wal
PRAGMA journal_mode=WAL;
CREATE TABLE vehicles (id INTEGER PRIMARY KEY NOT NULL, wx INTEGER, wy INTEGER, x FLOAT, y FLOAT, inMeta BOOLEAN, worldversion INTEGER, data BLOB);
INSERT INTO vehicles VALUES (5, 0, 0, 100.0, 100.0, 0, 253, x'00');
