CREATE TABLE ai_token_day (
  day TEXT PRIMARY KEY NOT NULL,
  input_tokens INTEGER NOT NULL CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL CHECK (output_tokens >= 0),
  unreported INTEGER NOT NULL CHECK (unreported >= 0)
);
PRAGMA user_version = 36;
