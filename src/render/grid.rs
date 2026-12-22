use std::num::NonZeroU16;

use serde::Deserialize;

/// Row and column sizes in display order.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub columns: Vec<Track>,
    pub rows: Vec<Track>,
}

/// The sizing rule for one row or column.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    /// Reserve this many terminal rows or columns.
    Exact(u16),
    /// Take a weighted share of the space left after exact tracks.
    Ratio(NonZeroU16),
}

/// A rectangle in terminal columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// Divides the terminal into configured rows and columns.
pub struct Grid {
    config: Config,
}

/// Grid boundaries resolved for a particular terminal size.
pub struct Layout {
    columns: Vec<u16>,
    rows: Vec<u16>,
}

impl Grid {
    /// Create a grid with the configured tracks.
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Resolve the configured tracks for this terminal size.
    pub fn with(&self, width: u16, height: u16) -> Layout {
        Layout {
            columns: bounds(&self.config.columns, width),
            rows: bounds(&self.config.rows, height),
        }
    }
}

impl Layout {
    /// Map inclusive, zero-based column and row bounds to a terminal rectangle.
    ///
    /// Returns None for reversed bounds or bounds outside the grid.
    pub fn area(&self, (x0, x1): (u16, u16), (y0, y1): (u16, u16)) -> Option<Area> {
        if x0 > x1 || y0 > y1 {
            return None;
        }
        let right = *self.columns.get(usize::from(x1) + 1)?;
        let bottom = *self.rows.get(usize::from(y1) + 1)?;
        let x = self.columns[usize::from(x0)];
        let y = self.rows[usize::from(y0)];
        Some(Area {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

fn bounds(tracks: &[Track], size: u16) -> Vec<u16> {
    let mut flexible = size;
    let mut total_weight = 0;
    for track in tracks {
        match track {
            Track::Exact(length) => flexible = flexible.saturating_sub(*length),
            Track::Ratio(ratio) => total_weight += u64::from(ratio.get()),
        }
    }

    let mut res = Vec::with_capacity(tracks.len() + 1);
    res.push(0);
    let mut exact = size - flexible;
    let mut weight = 0;
    let mut previous_flexible = 0;
    let mut offset = 0;
    for track in tracks {
        match track {
            Track::Exact(length) => {
                let length = (*length).min(exact);
                exact -= length;
                offset += length;
            }
            Track::Ratio(ratio) => {
                // Round cumulative shares so adjacent tracks share an edge.
                weight += u64::from(ratio.get());
                let boundary = (u64::from(flexible) * weight / total_weight) as u16;
                offset += boundary - previous_flexible;
                previous_flexible = boundary;
            }
        }
        res.push(offset);
    }
    res
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_uneven_screen_sizes_at_shared_boundaries() {
        let grid = Grid::new(toml::from_str("columns = [{ ratio = 1 }, { ratio = 1 }, { ratio = 1 }]\nrows = [{ ratio = 1 }, { ratio = 1 }]").unwrap());
        let layout = grid.with(10, 5);
        assert_eq!(
            layout.area((0, 0), (0, 1)),
            Some(Area {
                x: 0,
                y: 0,
                width: 3,
                height: 5
            })
        );
        assert_eq!(
            layout.area((1, 2), (1, 1)),
            Some(Area {
                x: 3,
                y: 2,
                width: 7,
                height: 3
            })
        );
    }

    #[test]
    fn exact_tracks_are_reserved_before_distributing_ratio_tracks() {
        let grid = Grid::new(toml::from_str(
            "columns = [{ ratio = 1 }, { exact = 3 }, { ratio = 2 }]\nrows = [{ exact = 2 }, { exact = 4 }]",
        ).unwrap());

        assert_eq!(
            grid.with(13, 5).area((1, 2), (1, 1)),
            Some(Area {
                x: 3,
                y: 2,
                width: 10,
                height: 3
            })
        );
        assert_eq!(
            grid.with(2, 5).area((1, 1), (0, 0)),
            Some(Area {
                x: 0,
                y: 0,
                width: 2,
                height: 2
            })
        );
    }

    #[test]
    fn rejects_reversed_and_out_of_bounds_ranges() {
        let grid = Grid::new(
            toml::from_str(
                "columns = [{ exact = 1 }, { ratio = 1 }]\nrows = [{ exact = 1 }, { ratio = 1 }]",
            )
            .unwrap(),
        );
        let layout = grid.with(80, 24);
        assert_eq!(layout.area((1, 2), (0, 1)), None);
        assert_eq!(layout.area((1, 0), (0, 1)), None);
        assert_eq!(layout.area((0, u16::MAX), (1, 1)), None);
    }
}
