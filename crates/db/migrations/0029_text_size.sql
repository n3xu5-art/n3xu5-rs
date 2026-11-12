-- UX-OPTIONS slice 3: text size. '' is normal; 's', 'l', 'xl' are crates/web/src/theme.rs's sizes.
ALTER TABLE users ADD COLUMN text_size TEXT NOT NULL DEFAULT '';
