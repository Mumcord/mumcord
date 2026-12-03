//! Reading a GitHub "list releases" document: version order and which entries count as
//! published releases. Shared by the app's own update check and the companion update notice
//! (spec 18), so both select stable releases the same way. Compiled on every platform,
//! including FreeBSD, which has no in-app updater.

/// A parsed `major.minor.patch[-pre]` version in SemVer order, so release candidates follow each
/// other and come before their release (`0.8.0-rc.1` < `0.8.0-rc.2` < `0.8.0`). Build metadata
/// (`+…`) does not count.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(semver::Version);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut version = semver::Version::parse(text.trim().trim_start_matches('v')).ok()?;
        version.build = semver::BuildMetadata::EMPTY;
        Some(Self(version))
    }

    pub fn is_prerelease(&self) -> bool {
        !self.0.pre.is_empty()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// One published release of the list.
pub struct Listed<'a> {
    /// The tag as GitHub reports it, e.g. `v0.6.1`; untrusted.
    pub tag: &'a str,
    pub version: Version,
    /// Flagged as pre-release by GitHub, or a version with a pre-release suffix.
    pub prerelease: bool,
}

/// The release in one entry of the list; `None` for a draft and for a tag that is not a version.
pub fn listed(release: &serde_json::Value) -> Option<Listed<'_>> {
    let flag = |key| release.get(key).and_then(serde_json::Value::as_bool);
    if flag("draft") == Some(true) {
        return None;
    }
    let tag = release.get("tag_name")?.as_str()?;
    let version = Version::parse(tag)?;
    let prerelease = flag("prerelease") == Some(true) || version.is_prerelease();
    Some(Listed {
        tag,
        version,
        prerelease,
    })
}
