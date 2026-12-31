-- One outgoing link per artifact: a design carries a single design system
-- (or other linked artifact), while any number of artifacts may point at the
-- same target. The unique index makes the cap a database invariant; the
-- handler refuses a second link with a clearer conflict error before this
-- backstop is ever hit.
CREATE UNIQUE INDEX idx_artifact_links_from ON artifact_links (from_id);
