# Owned SSH file transfer retirement

The files backend registers the actual worker handle for explicit data
transfers and desktop transfer handoffs. Each launched local capture for the
SCP operation, upload/download sizing and progress, and transfer preparation,
publication or cleanup is counted until an OS exit is observed. A scoped
progress worker must also end before the transfer worker can join. A closed
panel, a cancel flag, or an already published result does not certify any of
those events. A missing OS status or a panicked worker remains unconfirmed.

The dormant admission/wait API sends no signal and is not wired into Lock Now.
Existing transfer commands, trust/credentials, live progress sampling, timeouts
and cancellation are unchanged. Normal file browsing and mutations, detached
editor/terminal paths, and other SSH and Docker captures do not join the
transfer tracker. The receipt covers app-owned local processes, not surviving
descendants or any remote process or service. Verification uses synthetic local
dummy commands only, and does not contact a host or run native Windows.
