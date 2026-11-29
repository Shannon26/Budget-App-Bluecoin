-- Persist per-turn redacted provider inputs, verbatim assistant payloads,
-- preserved reasoning_details, and user-visible thinking text with the active
-- draft until it is saved or discarded.
ALTER TABLE draft_prompts ADD COLUMN thinking TEXT;
ALTER TABLE draft_prompts ADD COLUMN provider_user_content TEXT;
ALTER TABLE draft_prompts ADD COLUMN provider_assistant_content TEXT;
ALTER TABLE draft_prompts ADD COLUMN reasoning_details_json TEXT;
