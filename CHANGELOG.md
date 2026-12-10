# 1.0.0-rc.2

- New installs start with application selection. Upgrades keep the previous scope.
- Settings drafts survive navigation. Startup is checked against the current executable and changed only on request.
- The same hotkey can be registered again after a conflict. Live key previews ignore updates from previous subscriptions.
- The Windows fixture verifies two consecutive conflicts while the original key stays held.
- The v3 layout updates the keyboard preview, settings and status cards. The tray has four icon states. The Releases button uses the configured public HTTPS URL.
- RC1 cannot read INI version 2. Keep a copy of the RC1 INI before updating if you expect to return to RC1.

- При первом запуске обработка ограничена выбранными приложениями. Обновление сохраняет прежнюю область.
- Черновик настроек сохраняется при смене вкладок. Автозапуск сверяет путь к EXE и меняется по запросу.
- Горячую клавишу можно повторно зарегистрировать после конфликта. Индикация игнорирует устаревшие состояния.
- Самотест Windows проверяет два последовательных конфликта при удержании первой клавиши.
- Макет v3 обновляет индикацию клавиш, настройки и состояния. Для трея подготовлены четыре значка. Кнопка «Релизы» использует заданный публичный HTTPS-адрес.
- RC1 не читает INI версии 2 и считает его повреждённым. Если планируется откат, сохраните копию INI rc.1 перед обновлением.

# 1.0.0-rc.1

- The Windows window stays within the current monitor work area. The renderer repaints changed regions and keeps native control names and positions stable during key previews.
- The navigation indicator follows the Windows animation preference. Pointer and keyboard focus feedback use the native control bounds.
- A write failure preserves the previous settings file. Turning processing off still takes effect for the current session, and the global shortcut preserves pending Settings edits.

# 0.5.0 · release candidate
* Replace the resource-based layout with three native, event-painted screens and first-run onboarding. Add RU/EN rendering fixtures, visible-only key preview, and manual elevation.
* Preserve previous settings, add startup cleanup and copyable diagnostics.
* Expand the input test sample and export percentile tables separately from the portable package.
