//! "Als Mono" (ADR 0027, Nachtrag "Eingang je Spur"): eine Stereo Aufnahme, bei der nur eine
//! Seite etwas hatte, spielt danach aus einer einkanaligen Datei mittig, und die Spur nimmt beim
//! nächsten Mal gleich diesen einen Eingang auf. Die alte Datei bleibt, der Schritt ist umkehrbar.

use std::collections::BTreeSet;

use rustdaw_model::{AssetId, ClipContent, InputChannels, Project, TrackId};

use crate::history::{Commands, Edit};

/// Tausch auf einer Spur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonoSwap {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Aufnahme, nur für das Label.
    pub name: String,
    /// Die Stereo Datei.
    pub stereo: AssetId,
    /// Die einkanalige Datei.
    pub mono: AssetId,
    /// Eingang der Spur vorher.
    pub from: Option<InputChannels>,
    /// Eingang der Spur nachher.
    pub to: Option<InputChannels>,
}

impl MonoSwap {
    /// Setzt in Clips und Takes der Spur `new` statt `old`.
    fn swap(
        &self,
        project: &mut Project,
        (old, new): (AssetId, AssetId),
        input: Option<InputChannels>,
    ) {
        let Some(track) = project.track_mut(self.track) else {
            return;
        };
        track.input = input;
        for clip in &mut track.clips {
            if let ClipContent::Audio { asset, .. } = &mut clip.content
                && *asset == old
            {
                *asset = new;
            }
        }
        let takes = track.take_groups.iter_mut().flat_map(|g| &mut g.takes);
        for take in takes.filter(|t| t.asset == old) {
            take.asset = new;
        }
    }
}

/// "Als Mono" für alle Spuren einer Aufnahme, ein Undo Schritt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsMonoEdit {
    /// Je Spur ein Tausch.
    pub swaps: Vec<MonoSwap>,
}

impl Edit for AsMonoEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        for s in &self.swaps {
            s.swap(project, (s.stereo, s.mono), s.to);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        for s in self.swaps.iter().rev() {
            s.swap(project, (s.mono, s.stereo), s.from);
        }
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        out.extend(self.swaps.iter().flat_map(|s| [s.stereo, s.mono]));
    }

    fn approx_bytes(&self) -> usize {
        let names: usize = self.swaps.iter().map(|s| s.name.capacity()).sum();
        std::mem::size_of_val(self)
            + self.swaps.capacity() * std::mem::size_of::<MonoSwap>()
            + names
    }

    fn label(&self) -> String {
        match self.swaps.as_slice() {
            [one] => format!("{} als Mono", one.name),
            many => format!("{} Aufnahmen als Mono", many.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Clip, Fades, Rgb, Take, TakeGroup, Tick, Track, TrackKind};

    fn clip(p: &mut Project, asset: u32) -> Clip {
        Clip {
            id: p.next_clip_id(),
            start: Tick(0),
            length: Tick(10),
            offset: Tick(3),
            name: "x".into(),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(asset),
                gain_db: 0.0,
                fades: Fades::NONE,
                warp: None,
            },
            comp_of: None,
        }
    }

    fn assets(p: &Project) -> Vec<u32> {
        let clips = p.tracks[0].clips.iter().map(|c| match c.content {
            ClipContent::Audio { asset, .. } => asset.0,
            _ => u32::MAX,
        });
        let takes = p.tracks[0].take_groups.iter().flat_map(|g| &g.takes);
        clips.chain(takes.map(|t| t.asset.0)).collect()
    }

    #[test]
    fn it_swaps_clips_takes_and_the_input_in_one_step_and_back() {
        let mut p = Project::new("t");
        let track = p.next_track_id();
        p.tracks
            .push(Track::new(track, "Voc", Rgb(1, 2, 3), TrackKind::Audio));
        for asset in [7, 8, 7] {
            let clip = clip(&mut p, asset);
            p.tracks[0].clips.push(clip);
        }
        let take = Take {
            id: p.next_take_id(),
            name: "Take 1".into(),
            asset: AssetId(7),
            offset: Tick(0),
            lead: Tick(0),
            length: Tick(10),
            gain_db: 0.0,
        };
        let group = TakeGroup {
            id: p.next_take_group_id(),
            start: Tick(0),
            length: Tick(10),
            takes: vec![take],
            comp: Vec::new(),
        };
        p.tracks[0].take_groups.push(group);
        let before = p.clone();
        let edit = AsMonoEdit {
            swaps: vec![MonoSwap {
                track,
                name: "Voc 01".into(),
                stereo: AssetId(7),
                mono: AssetId(9),
                from: None,
                to: Some(InputChannels::Mono(0)),
            }],
        };
        edit.apply_project(&mut p);
        assert_eq!(assets(&p), [9, 8, 9, 9]);
        assert_eq!(p.tracks[0].input, Some(InputChannels::Mono(0)));
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        let mut kept = BTreeSet::new();
        edit.assets(&mut kept);
        assert_eq!(kept, BTreeSet::from([AssetId(7), AssetId(9)]));
        assert_eq!(edit.label(), "Voc 01 als Mono");
    }
}
