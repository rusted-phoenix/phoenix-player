# Changelog

What changed in each release of Phoenix Player, newest first. Each version's section is
also its release notes on GitHub.

## [Unreleased]

### Changed
- Windows: the mouse wheel now scrolls smoothly instead of jumping a fixed step per notch;
  spinning the wheel glides continuously. In the player the wheel still changes the volume
  one step per notch.
- Posters appear faster: opening Movies or Series shows the first rows right away, images fade
  in quicker, and many more posters stay cached on disk, so scrolling back doesn't download
  them again.

### Fixed
- Windows: scrolling and loading more titles is much smoother (about twice the frame rate,
  no more half-second freezes).
- Windows: much less likely to crash while scrolling quickly through Movies or Series when
  an overlay tool such as RivaTuner Statistics Server is running.

## [0.1.0] - 2026-11-29

First public release.
