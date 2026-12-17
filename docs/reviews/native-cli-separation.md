# Native/CLI separation proposal

The native boundary is `387510608d9694072b39b8059ce0815e6a8db13f`.
It contains exact-room leave, decrypted history retrieval and pre-send membership
synchronization, plus formatting. The CLI was first introduced in `fbb2998`.
Companion iOS currently pins the native boundary; its canonical detached checkout
and generated artifacts are not changed by CLI work.

Recommended organization:

1. A native-only PR ending at `3875106`, targeting main, with room-leave, history
   and inviter-first acceptance evidence. No CLI crate, npm packaging or CLI
   workflow is required for this change.
2. A stacked CLI PR based on that native boundary (retarget after native merge).
   Keep all CLI commits and subsequent fixes together, including
   `validate_direct_members` and `send_text_to_peer`: those later core additions
   enforce the CLI's exact-peer restriction and are not required by iOS's existing
   `send_text` interface. Keep the CLI workspace/Cargo.lock/CI changes with it.

This is a proposal, not an executed branch rewrite. PR #1 remains on its existing
branch so no reviewed head is silently replaced and no iOS pin is advanced.
If native changes are squash-merged, rebase the CLI delta onto that actual merged
commit rather than assuming the old ancestor remains in main.

MAS I1-19/I1-23 remain production qualification blockers, not changes to make in
either PR. Stock MAS remains the development/staging profile. No security tests
are disabled or weakened. The separate P1 fixture overwrite of a 0444 discovery
file is not changed here; the dedicated CLI acceptance runner does not exercise
that unrelated mutation and does not replace the full P1/security suites.

Astra's supplied live native evidence is external review evidence, not a claim of
local execution by Prosper. The new runner `python3 scripts/check-cli-stack` runs
native two-phone/inviter-first cases and the actual CLI SAS subprocess against a
fresh disposable stack. The new verification regression must pass on the exact
candidate head; compiling it is insufficient.
