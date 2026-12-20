//! Read only the checked-in sample JPEGs. SKU media writes use the usual storage port.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::domain::{
    error::{Error, Result},
    stored_files::MAX_PHOTO_INPUT_BYTES,
};

const DIRECTORY: &str = "data/playground_photos";

pub(crate) struct Photos(PathBuf);

impl Photos {
    pub fn from_working_directory() -> Self {
        Self(DIRECTORY.into())
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let path = Path::new(name);
        if path.file_name().and_then(|part| part.to_str()) != Some(name) {
            return Err(Error::internal("Invalid playground sample photo name"));
        }
        read_sample(&self.0.join(path))
    }

    /// BI only: when the requested JPEG is missing, choose the first sorted sample.
    pub fn preferred_or_fallback(&self, name: Option<&str>) -> Result<Option<Vec<u8>>> {
        if let Some(name) = name
            && self.0.join(name).is_file()
        {
            return self.read(name).map(Some);
        }
        let Some(first) = self.jpgs()?.into_iter().min() else {
            return Ok(None);
        };
        read_sample(&first).map(Some)
    }

    fn jpgs(&self) -> Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(Error::internal(format!(
                    "Cannot list playground samples: {}",
                    error.kind()
                )));
            }
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry
                .map_err(|error| {
                    Error::internal(format!("Cannot list playground samples: {}", error.kind()))
                })?
                .path();
            if path.extension().is_some_and(|extension| extension == "jpg") && path.is_file() {
                files.push(path);
            }
        }
        Ok(files)
    }
}

fn read_sample(path: &Path) -> Result<Vec<u8>> {
    let read_error = |error: io::Error| {
        Error::internal(format!(
            "Cannot read playground sample photo: {}",
            error.kind()
        ))
    };
    let oversized = || Error::internal("Playground sample photo exceeds the upload limit");
    let metadata = fs::symlink_metadata(path).map_err(read_error)?;
    if !metadata.is_file() {
        return Err(Error::internal(
            "Playground sample photo must be a regular file",
        ));
    }
    let limit = MAX_PHOTO_INPUT_BYTES as u64;
    if metadata.len() > limit {
        return Err(oversized());
    }
    let mut file = fs::File::open(path).map_err(read_error)?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if file.read(&mut [0]).map_err(read_error)? != 0 {
        return Err(oversized());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::playground::bi_skus;

    #[test]
    fn both_sample_selection_paths_bound_reads() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp =
            Temp(std::env::temp_dir().join(format!("playground-photos-{}", uuid::Uuid::new_v4())));
        fs::create_dir(&temp.0).unwrap();
        let photos = Photos(temp.0.clone());
        assert!(photos.read("missing-required.jpg").is_err());
        assert_eq!(photos.preferred_or_fallback(None).unwrap(), None);

        let path = temp.0.join("first.jpg");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_PHOTO_INPUT_BYTES as u64 + 1)
            .unwrap();
        for result in [
            photos.preferred_or_fallback(Some("first.jpg")),
            photos.preferred_or_fallback(Some("missing.jpg")),
        ] {
            assert_eq!(
                result.unwrap_err().to_string(),
                "Playground sample photo exceeds the upload limit"
            );
        }
        fs::write(&path, b"tiny sample").unwrap();
        assert_eq!(
            photos
                .preferred_or_fallback(Some("first.jpg"))
                .unwrap()
                .unwrap(),
            b"tiny sample"
        );
        assert_eq!(
            photos
                .preferred_or_fallback(Some("missing.jpg"))
                .unwrap()
                .unwrap(),
            b"tiny sample"
        );
    }

    #[test]
    fn test_bi_catalog_photos_exist_or_fallback_dir() {
        let photos = Photos::from_working_directory();
        assert!(photos.0.is_dir());
        let jpgs = photos.jpgs().unwrap();
        assert!(jpgs.len() >= 40);
        let missing = bi_skus()
            .unwrap()
            .into_iter()
            .filter(|sku| !photos.0.join(sku.item.photo.as_deref().unwrap()).is_file())
            .count();
        assert!(missing <= 5);
        let fallback = photos
            .preferred_or_fallback(Some("missing-demo-photo.jpg"))
            .unwrap()
            .unwrap();
        assert_eq!(fallback, fs::read(jpgs.iter().min().unwrap()).unwrap());
        assert_eq!(
            Photos(photos.0.join("missing"))
                .preferred_or_fallback(None)
                .unwrap(),
            None
        );
    }
}
