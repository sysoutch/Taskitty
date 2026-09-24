If the user wants you to do something you're not trained on, check the markdown files in `.agents` and `.agents/skills/`.
on session start, always read the memory bank.
Session start rules and Taskitty task-recording workflow live in `.agents/skills/taskitty/SKILL.md` (single source of truth) — read it before acting.
Before you build the release build or api build, stop open instances and running api, otherwise exe replacement will fail.
when you are done, commit your changes but do not push yet.