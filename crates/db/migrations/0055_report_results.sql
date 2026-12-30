-- What reports turned out to be (Nova, 2026-12-30: "for all reports we should statistically track truth
-- vs lie"). An admin picks a result when they close a report.

-- The result of a report that we still have. It goes with its ticket.
CREATE TABLE report_results (
  ticket_id  INTEGER PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL,   -- as on /report
  month      TEXT NOT NULL,   -- when the report arrived: '2026-12' (UTC)
  result     TEXT NOT NULL CHECK (result IN ('true', 'mistake', 'false', 'unknown'))
);

-- The count of the ones that are gone: no ticket, no name, no address, no day.
CREATE TABLE report_counts (
  kind    TEXT NOT NULL,
  month   TEXT NOT NULL,
  result  TEXT NOT NULL,
  n       INTEGER NOT NULL,
  PRIMARY KEY (kind, month, result)
) WITHOUT ROWID;
CREATE TRIGGER report_results_counted AFTER DELETE ON report_results BEGIN
  INSERT INTO report_counts (kind, month, result, n) VALUES (OLD.kind, OLD.month, OLD.result, 1)
    ON CONFLICT (kind, month, result) DO UPDATE SET n = n + 1;
END;
