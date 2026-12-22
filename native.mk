# The Tauri apps (`apps/dap`, `apps/apk`) and their shell (`packages/native`) are outside the
# Cargo workspace: the root targets never build them, since they need WebKitGTK or the Android
# NDK.

.PHONY: native-check dev-desktop dev-apk

native-check:
	bash scripts/tests/native.sh

dev-desktop:
	pnpm --filter @copilot/dap tauri:dev

dev-apk:
	pnpm --filter @copilot/apk tauri:dev
