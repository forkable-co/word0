-- The content-plane origin of a document: when a word0 document was opened from
-- a file0 library document (the suite document service), this is that file0
-- document's id. NULL for documents created or uploaded directly in word0.
--
-- It lets word0's save path target the originating file0 document — "edit in
-- place": serialise the current document and write it back as a rendition onto
-- that file0 document (as pdf0 writes a `pdf` rendition). file0 still owns the
-- document and enforces `edit`; word0 is an editor over the content plane.
alter table documents add column file0_id uuid;
