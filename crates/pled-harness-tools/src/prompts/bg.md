Inspect, tail or kill tasks; never poll running ones — end your turn, <task_finished> wakes you.
Status, tail and list on work that is still running are refused after the first
couple of calls; `list`, `status` and `tail` are for finished tasks, and
`progress` reports current/total or percent for a task you are supervising. A
task's end is delivered to you automatically as a message — continue with
independent work or end your turn rather than polling or sleeping for it.
