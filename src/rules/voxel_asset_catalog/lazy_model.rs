use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::assets::mix_archive::Reread;
use crate::assets::model_file::Model;

pub struct LazyModel {

    file: String,

    source: Option<Reread>,

    digest: u64,

    admission: Mutex<Option<Arc<Model>>>,

    drawn: OnceLock<Arc<Model>>,
}

impl std::fmt::Debug for LazyModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyModel")
            .field("file", &self.file)
            .field("digest", &format_args!("{:016x}", self.digest))
            .field("decoded", &self.is_decoded())
            .finish()
    }
}

impl LazyModel {

    pub fn admitting(file: String, source: Option<Reread>, digest: u64, model: Model) -> Self {
        Self {
            file,
            source,
            digest,
            admission: Mutex::new(Some(Arc::new(admission_skeleton(model)))),
            drawn: OnceLock::new(),
        }
    }

    pub fn released(file: String, source: Option<Reread>, digest: u64) -> Self {
        Self {
            file,
            source,
            digest,
            admission: Mutex::new(None),
            drawn: OnceLock::new(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn decoded(model: Arc<Model>) -> Self {
        Self {
            file: String::new(),
            source: None,
            digest: 0,
            admission: Mutex::new(None),
            drawn: OnceLock::from(model),
        }
    }

    pub fn admission(&self) -> Arc<Model> {
        let held = self
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        held.unwrap_or_else(|| Arc::clone(self.drawn()))
    }

    fn is_decoded(&self) -> bool {
        self.drawn.get().is_some()
    }

    fn drawn(&self) -> &Arc<Model> {
        self.drawn.get_or_init(|| self.decode())
    }

    fn decode(&self) -> Arc<Model> {
        let decoded = match self.source.as_ref().and_then(Reread::read) {
            Some(bytes) if super::fnv1a64(&bytes) == self.digest => {
                Model::from_glb(&bytes).map_err(|error| error.to_string())
            }
            Some(_) => Err("its bytes differ from those bound".into()),
            None => Err("it cannot be read again".into()),
        };
        Arc::new(decoded.unwrap_or_else(|why| {
            log::warn!("Model={} is not drawn: {why}", self.file);
            empty()
        }))
    }
}

impl std::ops::Deref for LazyModel {
    type Target = Model;

    fn deref(&self) -> &Model {
        self.drawn()
    }
}

pub fn end_binding<'a>(models: impl Iterator<Item = &'a Arc<LazyModel>>) {
    for model in models {
        *model
            .admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }
}

fn admission_skeleton(mut model: Model) -> Model {
    model.images = Vec::new();
    model.animations = Vec::new();
    for primitive in model
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        primitive.normals = None;
        primitive.uvs = None;
        primitive.colors = None;
        primitive.indices = Vec::new();
    }
    model
}

fn empty() -> Model {
    Model {
        nodes: Vec::new(),
        parents: Vec::new(),
        roots: Vec::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        images: Vec::new(),
        animations: Vec::new(),
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::model_file::{ModelPart, test_glb::box_model};

    fn lazy(bytes: &[u8]) -> LazyModel {
        let model = Model::from_glb(bytes).unwrap();
        LazyModel::admitting(
            "TANK.GLB".into(),
            Some(Reread::from(Arc::<[u8]>::from(bytes))),
            super::super::fnv1a64(bytes),
            model,
        )
    }

    #[test]
    fn admission_checks_the_skeleton_and_the_first_draw_decodes_in_full() {
        let glb = box_model(2.0, 1.0, 4.0, &["turret0"]);
        let full = Model::from_glb(&glb).unwrap();
        let model = Arc::new(lazy(&glb));
        let skeleton = model.admission();
        assert_eq!(skeleton.body_bounds(), full.body_bounds());
        assert_eq!(
            skeleton.part(ModelPart::Turret(0)),
            full.part(ModelPart::Turret(0))
        );
        assert!(skeleton.meshes[0].primitives[0].indices.is_empty());
        end_binding([&model, &model].into_iter());
        assert!(
            model.admission.lock().unwrap().is_none(),
            "skeleton dropped"
        );
        assert!(!model.is_decoded());
        assert_eq!(*model.drawn(), Arc::new(full));
        let first = Arc::as_ptr(model.drawn());
        assert_eq!(Arc::as_ptr(&model.admission()), first, "decoded once");
        assert!(model.is_decoded());
    }

    #[test]
    fn a_file_whose_bytes_changed_draws_nothing() {
        let glb = box_model(2.0, 1.0, 4.0, &[]);
        let other = box_model(3.0, 1.0, 4.0, &[]);
        let model = LazyModel::released(
            "TANK.GLB".into(),
            Some(Reread::from(Arc::<[u8]>::from(other.as_slice()))),
            super::super::fnv1a64(&glb),
        );
        assert!(model.nodes.is_empty());
        assert!(model.body_bounds().is_none());
    }
}
