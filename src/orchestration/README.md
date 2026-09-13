# Autonomous orchestration (planned)

The next phase will compose Taskitty's verified local API with Cline agents:

`Taskitty -> planner -> coder -> tester -> reviewer -> Taskitty update`

It must persist a checkpoint before dispatch, enforce configurable concurrency,
and require a Taskitty-backed claim before any specialized agent begins work.
The coordinator must stop on configured conditions and must not fetch another
task until the current task has an explicit recorded outcome. This directory is
intentionally documentation-only until the Taskitty contract is implemented.
