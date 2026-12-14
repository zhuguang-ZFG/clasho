# Authority and worktree mirror differences

The authority tree is `<workspace-root>/docs/superpowers/`; the publishable mirror is `docs/superpowers/` in this worktree. Product requirements and acceptance criteria must match. The only recorded text transformation allowed here is removal of local agent execution prompts from the mirror. Line-ending normalization is not a content difference.

| Mirror file | Recorded difference |
|---|---|
| `docs/superpowers/plans/2026-12-06-clasho-desktop-reader.md` | [desktop-reader-prompt.md](desktop-reader-prompt.md) |
| `docs/superpowers/plans/2026-12-06-clasho-phase0.md` | [phase0-prompt.md](phase0-prompt.md) |
| `docs/superpowers/plans/2026-12-08-clasho-welfare-checkin.md` | [welfare-checkin-prompt.md](welfare-checkin-prompt.md) |
