# Achievements: ours, and mirrored from elsewhere

*Written 2026-11-18. Nova: "eventually we want to be able to at least mirror existing game
achievement systems and the like." Status: a direction, nothing designed in detail. It joins PLAN
row 5.5 (a Matrix-social layer over Playnite and Heroic, Steam account linking).*

## 1. Our own

An achievement is **data**: a name, a description, and a condition over a game's event log, such
as "win four-in-a-row in under 10 moves" or "flip 10 discs in one reversi move". Because every
game is a replayable log (`MAP-GAMES.md` §5), the server can check a claimed achievement by
replaying the game. Nothing is trusted from the client. Achievements need sign-in and storage, so
they arrive with saved games (the serious-updates deploy).

## 2. Mirrored

A member links an outside account, and n3xu5 shows that account's achievements next to ours,
read-only, labelled with where they came from. Candidates, to check before anything is built:

| Source | What it offers | To check |
|---|---|---|
| Steam | Per-game achievement lists and a player's unlocks, through its Web API, for public profiles | Key terms, rate limits, what a private profile returns |
| RetroAchievements | Achievements for classic console games, with a public API | Terms, and whether it allows mirroring |
| Xbox, PlayStation | Achievement and trophy data | Mostly no open API for third parties: likely not possible |
| GOG, Epic Games Store | Achievements inside their launchers | Whether there's any API at all; Heroic and Playnite may already read them |

Rules for any mirror: only with the member's own link; refresh on request, never by crawling;
store only what's shown; unlinking deletes the copy. Upstream first (WORKFLOW, SLIM): if Playnite
or Heroic already read these, bridge to them rather than writing a second reader.

## 3. Achievements and ratings

They stay separate. Ratings measure skill against opponents (`GAME-RATINGS.md`); achievements
record things done. An achievement can never change a rating.
