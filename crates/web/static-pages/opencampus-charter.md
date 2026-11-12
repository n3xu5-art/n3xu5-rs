# OpenCampus charter (draft, 2026-11-12)

*Draft for Nova's review. This is the one document published about OpenCampus until the campus
itself goes live.*

## What OpenCampus is

OpenCampus is a place to learn that doesn't own you. It is an alternative to course platforms
like Canvas and Blackboard, built as part of n3xu5, the democratic, free-software co-op, and it
follows the co-op's standards.

A course is a map, not a march. Each course is a graph of ideas and the prerequisites between
them. What a learner can open next is worked out from that graph and from what they have actually
shown they understand. The week-by-week schedule is a suggestion that never locks anyone out.

## What it promises

**1. Feedback is the point.** Explanations are easy to find now; knowing whether you've understood
is not. Every idea in a course carries up to three checks, from recognising it to using it to
making something with it. A check stays hidden until you say you've tried the prompt, so it
teaches rather than gives the answer away. An idea with no check can't be marked done.

**2. It works without a machine thinking for you.** The part that decides what you know and what
opens next is plain, inspectable logic, with no AI model anywhere in it. Turn off every AI feature
and the campus still works. A test checks this on every change.

**3. Your coursework is yours.** What you write (submissions, your journal) is encrypted in your
browser with your own key before it is stored, so the people running the campus can't read it.
What the campus can see is said plainly: who is enrolled in what, when, and how far along. Until
that encryption is in place, nobody is enrolled.

**4. It reads without JavaScript.** Course pages are plain HTML. They work in any browser, with
scripts off, and on slow connections, and there is no script on them to attack.

**5. Copyright is respected in the data itself.** Course materials point at sources through
n3xu5's storage standards. Anything that can't be shared openly is marked so in the database, and
the database refuses to serve it where it isn't allowed. That rule can't be switched off for a
public course.

**6. You sign in with n3xu5.** There is no separate account to make. OpenCampus learns your
member name and nothing else about you, and it keeps your courses tied to your account even if you
change your name.

**7. You can leave.** Courses are written as plain text files anyone can read, edit and take
elsewhere. Your record can be exported. The code is free software (GPL-3.0-or-later).

## How it's built

The campus runs as its own small program beside n3xu5, kept separate on purpose: a fault in the
campus must not be able to reach the co-op's identity records. It is written in Rust, like the
rest of n3xu5, and every decision behind it is written down in the project's decision records.

## Where it stands

OpenCampus is not live. The first course exists as a private beta. The campus goes live when
coursework can be encrypted in the browser, the campus has been run by someone who didn't build
it, and the co-op agrees it's ready.
