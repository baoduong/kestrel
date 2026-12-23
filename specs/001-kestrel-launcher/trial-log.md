# The 14-day trial (SC-013)

Started **2026-12-22**. Ends **2027-01-05**.

Kestrel is the only launcher for these two weeks. The one thing to record is
every moment you reach for the old tool instead — what you were trying to do,
and why Kestrel did not do it.

A fallback is the most valuable bug report this project can produce: it marks
the exact point where the tool failed its one user. If this table is empty on
the last day, Kestrel is done for v1, regardless of what remains on any
backlog.

An entry takes ten seconds. It is meant to be written while annoyed, not
later from memory — later never comes, and the detail that mattered is the
one that gets lost.

## Fallbacks

| Date | Trying to do | Why Kestrel did not | Fixed in |
| --- | --- | --- | --- |
| | | | |

Leave the last column blank when writing the entry. It gets filled in when
the cause is found, which is how a line here turns into a change.

## Things that worked, worth not forgetting

Not required, and useful anyway. A trial that only records failures finishes
with a list that reads like a verdict against the tool, when the days nothing
went wrong are the point of the exercise.

| Date | What |
| --- | --- |
| 2026-12-22 | Installed, signed, permissions granted, Control-Space summons on first launch. |
| 2026-12-23 | Keyword expansion works in real applications, Telex included, and correctly declines in an application with its own text input. Closes S-04. |
| 2026-12-23 | File search finds files, Downloads included, once the folder permission is granted and the app relaunched. |
| 2026-12-23 | Launch, escape-restores-focus, empty state, keyword-collision refusal and restore-to-the-first-frame all behaved as specified. |

**Day 2 note.** No fallback to the previous tool was reported, and the defects found
that day came from working through quickstart deliberately rather than from daily
use. Two of them would have caused a fallback had they been met in daily use: a
snippet created while Kestrel ran never reached search, and `15 mins` converted
nothing. Both are fixed. Recorded here because a trial that only counts the moments
someone reached for the old tool will miss the ones where they would have.

## Verdict

Filled in on the last day.

- Fallbacks: _(count)_
- SC-013: _(met / not met)_
