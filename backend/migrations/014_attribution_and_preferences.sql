PRAGMA foreign_keys = ON;

-- Attribution is nullable so existing ledger rows remain valid and readable.
ALTER TABLE entries ADD COLUMN saved_by_member_id INTEGER REFERENCES members(id);
ALTER TABLE entries ADD COLUMN source_batch_id TEXT;
ALTER TABLE transfers ADD COLUMN saved_by_member_id INTEGER REFERENCES members(id);
ALTER TABLE transfers ADD COLUMN source_batch_id TEXT;
ALTER TABLE accounts ADD COLUMN saved_by_member_id INTEGER REFERENCES members(id);
ALTER TABLE accounts ADD COLUMN source_batch_id TEXT;

-- Existing filters become private to the original default member. New writes
-- always provide a member id; the nullable column keeps the migration additive.
ALTER TABLE saved_filters ADD COLUMN member_id INTEGER REFERENCES members(id);
UPDATE saved_filters SET member_id = 1 WHERE member_id IS NULL;

-- Pending transfer requests retain the sender-selected label ids until approval.
ALTER TABLE transfer_requests ADD COLUMN labels_json TEXT;

CREATE INDEX idx_entries_source_batch_id ON entries(source_batch_id);
CREATE INDEX idx_transfers_source_batch_id ON transfers(source_batch_id);
CREATE INDEX idx_accounts_source_batch_id ON accounts(source_batch_id);
CREATE INDEX idx_saved_filters_member_id ON saved_filters(member_id);
