//! Read only the checked-in sample JPEGs. SKU media writes use the usual storage port.

use std::{fs, io, path::PathBuf};

use crate::domain::error::{Error, Result};

const DIRECTORY: &str = "data/playground_photos";

pub(crate) struct Photos(PathBuf);

impl Photos {
    pub fn from_working_directory() -> Self {
        Self(DIRECTORY.into())
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        fs::read(self.0.join(name)).map_err(|error| {
            Error::internal(format!(
                "Cannot read playground sample photo: {}",
                error.kind()
            ))
        })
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
        fs::read(first).map(Some).map_err(|error| {
            Error::internal(format!(
                "Cannot read playground fallback photo: {}",
                error.kind()
            ))
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::playground::bi_skus;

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
