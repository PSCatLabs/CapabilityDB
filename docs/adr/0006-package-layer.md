# 0006: Package installation is a separate layer, after search works

**Decision.** Resolving, downloading and installing packages (M2) is built on top of the search tool and is not needed by it. Its dependencies stay out of the workspace until then.

**What the audits already settle** ([pscat](../audit/pscat-paintkit.md), [process](../audit/process-and-ecosystem.md)):
- An environment is one tree, `<env>/lib/<namespace>-<name>/`, of real files, run with `PSCAT_HOME=<env>` and `--read-root <env>`. pscat needs no change.
- One version of a package per environment. Two versions share global state and load each other's files.
- Libraries built into pscat are provided by the runtime, not installed.
- Released pscat only: 0.7.1 or later, tested on 0.8.0.

**Open.** The best resolver crate, `pubgrub`, is MPL-2.0; the owner decides.
