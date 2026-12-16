# Exact-room leave for native clients

`Chat::leave(room_id)` / Swift `Messenger.leave(room:)` sends the standard Matrix
leave request for exactly one known joined/invited room. It uses the existing
SDK-authenticated/renewed client transport, with HTTP retry disabled for this
request. It does not use SDK `Room::leave()`, which also leaves predecessor rooms
and can forget invitations. No forget request, database deletion, server upgrade
or replacement identity is required.

Clients must persist their intent before submission. On a timeout, cancellation,
or `RoomLeaveUncertain { http_status, matrix_code }`, sync and read
`roomMembership(roomId:)`; do not interpret an empty room list as success or
silently resubmit. An explicit retry must recheck the exact room. Already-synced
Left is a no-op; unknown/banned/knocked rooms cannot submit a new leave request.
A successful HTTP response is not a synthetic membership event: sync before
presenting a confirmed departure.

Membership now distinguishes Joined, Invited, Left, Banned and Unknown. Missing
or knocked rooms are Unknown. `roomSummaries()` includes joined/invited/left rooms
so consumers can reconcile departure on another device while retaining local
presentation/history. Active-member queries still return only joined/invited users.

Validation: workspace library tests (10) pass; all workspace tests compile.
The existing opt-in room integration acceptance scenario now checks exact-room
leave, Left after sync, preserved second-room membership, send refusal and a
repeated confirmed leave. That hosted scenario has NOT been executed for this
change. Apple packaging/consumer and app validation are recorded in the companion
PR; do not infer physical-device acceptance from these checks.
