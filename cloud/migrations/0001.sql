CREATE TABLE accounts (
  owner TEXT PRIMARY KEY,
  generation TEXT UNIQUE NOT NULL,
  records INTEGER NOT NULL DEFAULT 0 CHECK(records BETWEEN 0 AND 15000),
  bytes INTEGER NOT NULL DEFAULT 0 CHECK(bytes BETWEEN 0 AND 4194304)
);
CREATE TABLE sessions (
  hash TEXT PRIMARY KEY,
  account TEXT NOT NULL REFERENCES accounts(generation) ON DELETE CASCADE,
  expires INTEGER NOT NULL
);
CREATE INDEX session_owner ON sessions(account,expires);
CREATE TABLE library (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  account TEXT NOT NULL REFERENCES accounts(generation) ON DELETE CASCADE,
  key TEXT NOT NULL,
  value TEXT NOT NULL,
  UNIQUE(account,key)
);
CREATE INDEX changes ON library(account,seq);
CREATE TRIGGER added AFTER INSERT ON library BEGIN
  UPDATE accounts SET records=records+1, bytes=bytes+length(CAST(NEW.value AS BLOB))
  WHERE generation=NEW.account;
END;
CREATE TRIGGER removed AFTER DELETE ON library BEGIN
  UPDATE accounts SET records=records-1, bytes=bytes-length(CAST(OLD.value AS BLOB))
  WHERE generation=OLD.account;
END;
CREATE TRIGGER changed AFTER UPDATE ON library BEGIN
  UPDATE accounts SET bytes=bytes+length(CAST(NEW.value AS BLOB))-length(CAST(OLD.value AS BLOB))
  WHERE generation=NEW.account;
END;
