-- Optimistic-concurrency version for documents.
--
-- Per-document sharing (the authz slice) lets several editors hold `edit` on one
-- document. Without a guard, two read-modify-write cycles race: the second write
-- re-serializes a document parsed *before* the first write landed, silently
-- discarding the first editor's change. A monotonic `version` closes that: a
-- write may carry the version it read, and the server rejects it (409) if the
-- stored version has since moved. Every successful write bumps `version`.
--
-- Starts at 1; `updated_at` already exists but is a timestamp, not a safe compare
-- token (clock skew, equal timestamps within a tick), so a dedicated counter.

alter table documents add column version bigint not null default 1;
