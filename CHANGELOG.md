# Changelog

What changed in each release of Phoenix Player, newest first. Each version's section is
also its release notes on GitHub.

## [Unreleased]

### Added

- Casting works with videos your Chromecast or TV can't play by itself: Phoenix
  converts them on the fly on Windows (using the graphics card when it can), and if a
  device still refuses a video it automatically tries a more compatible version. While a
  converted video is casting, jumping to another time takes a few seconds.

### Fixed

- Android TV: moving around the on-screen keyboard with the remote no longer closes it
  while you type, so search and other text fields work with TV keyboards that react when
  a button is released.
- Casting to a Chromecast no longer fails at once with a long technical error.
- MKV files cast to a DLNA TV are now labelled with both MKV file types that TVs
  use, so TVs that rejected them may play them without conversion.

## [1.0.0] - 2026-12-04

First public release.
