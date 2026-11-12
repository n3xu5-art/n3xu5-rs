-- UX-OPTIONS slice 1: the member's choice of look. '' is the site's default; the names are
-- the presets in crates/web/src/theme.rs ('dark', 'light', 'contrast', 'system').
ALTER TABLE users ADD COLUMN theme TEXT NOT NULL DEFAULT '';
