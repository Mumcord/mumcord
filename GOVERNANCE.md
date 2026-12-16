# Governance

This document describes how the Mumcord project is run: who decides what, how decisions are made, and which roles exist with which responsibilities. It describes how the project works today; when that changes, this file changes with it.

## Project structure

Mumcord is developed in the [Mumcord organisation](https://github.com/Mumcord) on GitHub. The project has three groups of people:

- **Maintainers** lead the project. They set its direction, decide what is built, review and merge pull requests, and publish releases. The current maintainers are listed below.
- **Team members** are the members of the GitHub organisation. They work on Mumcord and its companion repositories (for example the relay [mumpeer](https://github.com/Mumcord/mumpeer), the bots [mumbot](https://github.com/Mumcord/mumbot) and the [plugin registry](https://github.com/Mumcord/plugins)).
- **Outside contributors** are everyone else who reports a bug, suggests an idea, sends a pull request, translates the interface or writes a plugin.

Mumcord is a small project. It does not have a foundation, a board or formal elections; the maintainers make the final decisions.

### Current maintainers

| Name                                                    | Roles                                         |
| ------------------------------------------------------- | --------------------------------------------- |
| [Tobias Vorwachs (ToBee94)](https://github.com/ToBee94) | Maintainer, release manager, reviewer (merge) |

The same people are listed with their signing duties in the [code signing policy](CODE_SIGNING.md#team-roles).

## How decisions are made

Decisions are made in public on GitHub, in this order:

1. **Issues.** Every bug, idea or task starts as an issue ([issue templates](https://github.com/Mumcord/mumcord/issues/new/choose)). Anyone can open one and comment. The maintainers label issues, assign them to a milestone and decide whether and when something is built.
2. **Specifications.** Larger features (epics) get a written specification in [`specs/`](specs/) before they are built (`specs/{nr}-{name}-specification.md`; the overview is [`specs/roadmap.md`](specs/roadmap.md)). The specification states the scope and the acceptance criteria. Only what the specification says is built; when something is unclear or contradictory, the question goes back to the maintainers instead of being guessed.
3. **Pull requests.** Code, documentation and translations change only through pull requests. A pull request is merged when its checks pass (build, tests, linters and the end-to-end tests, see [CONTRIBUTING.md](CONTRIBUTING.md)) and a maintainer has reviewed and accepted it. Contributions need the agreement to the [Contributor License Agreement](CONTRIBUTING.md#contributor-license-agreement).

Disagreements are discussed in the issue or the pull request. If no agreement is reached, the maintainers decide and explain the reason.

Security problems are the exception to "everything in public": they are reported and handled privately as described in the [security policy](SECURITY.md) until a fix is released.

## Roles and responsibilities

### Maintainer

- Sets the direction of the project and maintains the roadmap and the milestones.
- Accepts or declines issues, specifications and pull requests, and merges pull requests into `main` and the milestone branches.
- Handles security reports as described in [SECURITY.md](SECURITY.md) and enforces the [code of conduct](CODE_OF_CONDUCT.md).
- Manages access to the organisation, its repositories and its secrets (signing, release and CI credentials). Team members use multi-factor authentication, as the [code signing policy](CODE_SIGNING.md) requires.

### Release manager

- Cuts releases as described in [RELEASING.md](RELEASING.md): pushes the version tag on `main`, checks the draft release built by the release workflow, and publishes it by hand.
- Keeps release signing and integrity working ([CODE_SIGNING.md](CODE_SIGNING.md), [docs/release-signing.md](docs/release-signing.md)).
- Makes sure each release has its changelog section, third-party notices and checksums.

### Reviewer

- Reviews every pull request from people who are not committers before it is merged: correctness, tests, security (untrusted input, secrets, logging of personal data) and whether it matches the specification or issue.
- Checks that new logic comes with tests and that the CI checks are green (see the [test policy](CONTRIBUTING.md#test-policy)).

### Translator

- Translates and reviews the interface texts in [`ui/src/locales/`](ui/src/locales/), following the rules and word lists in the [glossary](ui/src/locales/GLOSSARY.md).
- Anyone can be a translator; translations come as pull requests or issues and are credited in the changelog.

### Plugin author

- Writes plugins for Mumcord with the plugin SDK and publishes them in a plugin repository ([docs/package-repository.md](docs/package-repository.md), [plugin docs](https://mumcord.github.io/plugins/docs/)).
- Signs the plugin packages with their own minisign key and maintains their plugins. Plugins run in Mumcord's sandbox; a plugin author is responsible for their plugin, not for Mumcord.
- Anyone can be a plugin author. Changes to the [official plugin registry](https://github.com/Mumcord/plugins) go through pull requests there like any other change.

### Outside contributor

- Reports bugs and ideas through the issue templates, sends pull requests following [CONTRIBUTING.md](CONTRIBUTING.md), and reports vulnerabilities privately ([SECURITY.md](SECURITY.md)).
- Is credited in the changelog for code, ideas, bug reports and translations.

## Becoming a team member or maintainer

There is no formal application. People who contribute regularly and carefully may be invited by the maintainers to join the organisation or to take on a role. A role can be given up at any time; access that is no longer needed is removed.

## Continuity

Today the project has one maintainer, who is also the only owner of the GitHub organisation. Everything needed to continue it is public (source, specifications, issues, build and release workflows), and the release signing material is held in the signing services and CI secrets described in [CODE_SIGNING.md](CODE_SIGNING.md) and [docs/release-signing.md](docs/release-signing.md), not on a single computer.

## Changes to this document

Changes to this document are made by pull request and decided by the maintainers.
