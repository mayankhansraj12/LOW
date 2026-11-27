//! Cells and their versions to [`crate::wire::CellPatch`]es (package R1): `Put` for new
//! or rebuilt cells, `Append` for thinking text and tool output, `Blocks` from the first
//! changed markdown block, `Meta` for streaming flags and tool summaries. Applying the
//! patches to the old cells must give the new cells (a property test lives here).
