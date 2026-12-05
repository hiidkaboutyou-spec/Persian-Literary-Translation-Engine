//! Optional credit and title overrides for the local publication, not source identity.
use super::error::ApplicationError;
use super::models::ProjectFile;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const MAX_FIELD_CHARS: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicationMetadata {
    pub revision: u32,
    pub edited_at: DateTime<Utc>,
    pub title: Option<String>,
    pub author: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationMetadataBasis {
    pub project_id: String,
    pub source_fingerprint: String,
    pub imported_at: DateTime<Utc>,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicationMetadataView {
    pub basis: PublicationMetadataBasis,
    pub inherited_title: String,
    pub title: Option<String>,
    pub author: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedPublicationMetadata {
    pub basis: PublicationMetadataBasis,
    pub title: Option<String>,
    pub author: Option<String>,
}

pub(super) fn view(manifest: &ProjectFile) -> Option<PublicationMetadataView> {
    let source = manifest.source.as_ref()?;
    // The source-aware EPUB writer preserves the original package metadata.
    if source.format.eq_ignore_ascii_case("epub") {
        return None;
    }
    let stored = manifest.publication_metadata.as_ref();
    Some(PublicationMetadataView {
        basis: PublicationMetadataBasis {
            project_id: manifest.project_id.clone(),
            source_fingerprint: source.fingerprint.clone(),
            imported_at: source.imported_at,
            revision: stored.map_or(0, |value| value.revision),
        },
        inherited_title: manifest.name.clone(),
        title: stored.and_then(|m| m.title.clone()),
        author: stored.and_then(|m| m.author.clone()),
    })
}

pub(super) fn update(
    manifest: &mut ProjectFile,
    edit: CheckedPublicationMetadata,
    now: DateTime<Utc>,
) -> Result<Option<PublicationMetadataView>, ApplicationError> {
    let current = view(manifest).ok_or_else(|| {
        ApplicationError::PublicationMetadataUnavailable(
            "Import a source other than EPUB to edit its publication title and author.".into(),
        )
    })?;
    if current.basis != edit.basis {
        return Err(ApplicationError::PublicationMetadataConflict);
    }
    let title = normalize(edit.title, "Title")?;
    let author = normalize(edit.author, "Author")?;
    if title == current.title && author == current.author {
        return Ok(None);
    }

    let revision = current.basis.revision.checked_add(1).ok_or_else(|| {
        ApplicationError::PublicationMetadataUnavailable(
            "Publication revision limit reached.".into(),
        )
    })?;
    manifest.publication_metadata = Some(PublicationMetadata {
        revision,
        edited_at: now,
        title,
        author,
    });
    manifest.updated_at = now;
    // Preserve the record and bytes of the earlier edition. The newly saved
    // title and author are only included by the next explicit export.
    if let Some(previous) = &mut manifest.export {
        previous.stale = true;
    }
    Ok(view(manifest))
}

fn normalize(value: Option<String>, label: &str) -> Result<Option<String>, ApplicationError> {
    let Some(value) = value else { return Ok(None) };
    if value.chars().count() > MAX_FIELD_CHARS
        || value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}')
        })
    {
        return Err(ApplicationError::PublicationMetadataUnavailable(format!(
            "{label} must be a single line of at most {MAX_FIELD_CHARS} characters."
        )));
    }
    let value = value.trim();
    Ok((!value.is_empty()).then(|| value.to_owned()))
}
