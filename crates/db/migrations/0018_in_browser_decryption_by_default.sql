-- D-32: encryption needs nothing from the member, so in-browser decryption is on for everyone
-- (new accounts set it when they're created). Anyone can still turn it off in their account.
UPDATE users SET js_enabled = 1;
