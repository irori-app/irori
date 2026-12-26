-- Initial D1 schema for addons.irori.app edge API.
-- Privacy invariant: never store raw IP addresses, subnet prefixes, or raw OAuth user IDs.

CREATE TABLE IF NOT EXISTS addon_metrics (
  addon_id TEXT PRIMARY KEY NOT NULL,
  downloads INTEGER NOT NULL DEFAULT 0 CHECK (downloads >= 0),
  upvotes INTEGER NOT NULL DEFAULT 0 CHECK (upvotes >= 0),
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS addon_upvotes (
  addon_id TEXT NOT NULL,
  voter_hmac TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (addon_id, voter_hmac)
);

CREATE INDEX IF NOT EXISTS idx_addon_upvotes_addon_id
  ON addon_upvotes (addon_id);

CREATE TABLE IF NOT EXISTS addon_authors (
  addon_id TEXT PRIMARY KEY NOT NULL,
  author_hmac TEXT NOT NULL,
  pr_number INTEGER,
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_addon_authors_author_hmac
  ON addon_authors (author_hmac);
