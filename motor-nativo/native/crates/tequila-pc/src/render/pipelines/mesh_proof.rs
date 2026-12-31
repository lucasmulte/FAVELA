//! Audit only live proof pipelines. A rewrite of the selected code is not
//! the same as replacing it with a different packed or joined program.
use super::{Codes, Made, Mutex, OnceLock, Pack, Pixel, Programs, Stage, lock};

#[derive(Clone, Copy)]
pub(super) struct Receipt {
    mesh: blake3::Hash,
    pixel: Option<blake3::Hash>,
    trimmed: bool,
}

impl Receipt {
    fn of(mesh: &[u8], pixel: Option<&[u8]>, trimmed: bool) -> Self {
        Self { mesh: blake3::hash(mesh), pixel: pixel.map(blake3::hash), trimmed }
    }

    fn check(self, reference: Self, stage: Stage) -> Result<&'static str, &'static str> {
        if self.trimmed != reference.trimmed {
            return Err("only one side was trimmed");
        }
        let (distinct, same_partner) = match stage {
            Stage::Mesh => (self.mesh != reference.mesh, self.pixel == reference.pixel),
            Stage::Pixel => (self.pixel != reference.pixel, self.mesh == reference.mesh),
            _ => return Err("not a mesh pair"),
        };
        if !same_partner {
            return Err("the other stage changed");
        }
        if !distinct {
            return Err("the selected stage became identical");
        }
        Ok(if self.trimmed { "trimmed" } else { "direct" })
    }
}

pub(super) type Audit = Option<Box<Mutex<Option<Receipt>>>>;

pub(super) fn watch(pack: &Pack, programs: &Programs) -> Audit {
    if pack.stable() || programs.first.stage != Stage::Mesh {
        return None;
    }
    static HASH: OnceLock<Option<u64>> = OnceLock::new();
    let hash = (*HASH.get_or_init(|| {
        if std::env::var("LARP_PC_RENDER_PROVE_BUILTIN").ok()?.trim() != "1" {
            return None;
        }
        u64::from_str_radix(std::env::var("LARP_PC_RENDER_PROVE").ok()?.trim(), 16).ok()
    }))?;
    let partner = matches!(&programs.pixel, Pixel::Of(p) if p.hash == hash);
    (programs.first.hash == hash || partner).then(|| Box::new(Mutex::new(None)))
}

/// Called only after successful creation, with the exact slices used for
/// the state stream. Reject a substitution made before the trim step.
pub(super) fn record(audit: &Mutex<Option<Receipt>>, programs: &Programs, codes: Codes<'_>, mesh: &[u8], pixel: Option<&[u8]>) {
    let (raw, partner) = match codes {
        Codes::Direct { first, pixel, .. } => (first, pixel),
        Codes::Scanned(pair) => (&*pair.first, pair.pixel.as_deref()),
    };
    let same_pixel = match &programs.pixel {
        Pixel::Of(p) => partner == Some(&*p.code),
        Pixel::None => partner.is_none(),
        Pixel::MaskAlone => false,
    };
    let valid = raw == &*programs.first.code && same_pixel
        && !std::env::var("LARP_PC_RENDER_MESH_VERTICES").is_ok_and(|s| s.trim() == "1");
    *lock(audit) = valid.then(|| Receipt::of(mesh, pixel, mesh != raw || pixel != partner));
}

impl Made {
    pub(in crate::render) fn proof_path(&self, reference: &Self, stage: Stage) -> Result<&'static str, &'static str> {
        let recipe = self.recipe.as_ref().ok_or("missing recipe")?;
        if recipe.programs.first.stage != Stage::Mesh {
            return if stage == Stage::Mesh { Err("missing mesh stage") } else { Ok("nonmesh") };
        }
        let read = |made: &Made| -> Option<Receipt> {
            let audit = made.recipe.as_ref()?.audit.as_deref()?;
            *lock(audit)
        };
        let active = read(self).ok_or("missing or replaced active mesh pair")?;
        active.check(read(reference).ok_or("missing or replaced reference mesh pair")?, stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_proof_requires_distinct_stage_and_same_partner() {
        let make = |a: &[u8], b: &[u8], trim| Receipt::of(a, Some(b), trim);
        for trim in [false, true] {
            let a = make(b"a", b"p", trim);
            let b = make(b"b", b"p", trim);
            let c = make(b"a", b"q", trim);
            let path = if trim { "trimmed" } else { "direct" };
            assert_eq!(a.check(b, Stage::Mesh), Ok(path));
            assert_eq!(a.check(c, Stage::Pixel), Ok(path));
            assert!(a.check(a, Stage::Mesh).is_err());
            assert!(b.check(c, Stage::Mesh).is_err());
            assert!(a.check(make(b"b", b"p", !trim), Stage::Mesh).is_err());
        }
    }
}
