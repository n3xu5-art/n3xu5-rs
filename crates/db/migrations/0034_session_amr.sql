-- How a co-op session's sign-in was proven (RS-123, MEMBER-SITES.md §9): the ID token's `amr`
-- (RFC 8176) as space-separated values, e.g. "pwd mfa otp". Making a site's version live records
-- it, and a site can require `mfa` in it. Null for sessions made before this column.
ALTER TABLE sessions ADD COLUMN amr TEXT;
