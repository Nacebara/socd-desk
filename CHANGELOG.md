# 1.0.0-rc.1

- The Windows window stays within the current monitor work area. The renderer repaints changed regions and keeps native control names and positions stable during key previews.
- The navigation indicator follows the Windows animation preference. Pointer and keyboard focus feedback use the native control bounds.
- A write failure preserves the previous settings file. Turning processing off still takes effect for the current session, and the global shortcut preserves pending Settings edits.

# 0.5.0 · release candidate
* Replace the resource-based layout with three native, event-painted screens and first-run onboarding. Add RU/EN rendering fixtures, visible-only key preview, and manual elevation.
* Preserve previous settings, add startup cleanup and copyable diagnostics.
* Expand the input test sample and export percentile tables separately from the portable package.
