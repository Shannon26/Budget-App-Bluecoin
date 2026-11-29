-- Persist the current structured follow-up question with the private draft so
-- an explicit target choice remains safe and understandable after reload.
ALTER TABLE drafts ADD COLUMN question_json TEXT;
