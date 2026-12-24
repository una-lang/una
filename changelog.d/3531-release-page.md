- **The release page opens with the user's notes** (#3531). `scripts/release-publish.sh` puts the page of a release together, as `release-notes.md`: the notes of `docs/release-notes/<version>.md`, the version's `CHANGELOG.md` section, or a link to it when the page would pass GitHub's limit of 125,000 characters, the validation summary, and the commit of the archives. A missing part stops it, and `scripts/local-release.sh` stops before the builds when a version has no user's notes.
editions: none
kind: none
