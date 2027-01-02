"""Static regression checks for the NSIS installer shortcut configuration."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "installer" / "TianruoOCR.nsi"


class InstallerShortcutTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.raw = SCRIPT.read_bytes()
        cls.text = cls.raw.decode("utf-8-sig")

    def test_script_has_utf8_bom_for_chinese_shortcut_names(self) -> None:
        self.assertTrue(self.raw.startswith(b"\xef\xbb\xbf"), "NSIS must parse Chinese names as UTF-8")
        self.assertIn('!define ShortcutName "天若 OCR.lnk"', self.text)
        self.assertIn('!define UninstallShortcutName "卸载天若 OCR.lnk"', self.text)
        self.assertIn('!define LegacyShortcutName "澶╄嫢 OCR.lnk"', self.text)
        self.assertIn('!define LegacyUninstallShortcutName "鍗歌浇澶╄嫢 OCR.lnk"', self.text)

    def test_per_user_install_context_is_explicit(self) -> None:
        self.assertIn("RequestExecutionLevel user", self.text)
        self.assertIn('InstallDir "$LOCALAPPDATA\\Programs\\TianruoOCR"', self.text)
        self.assertGreaterEqual(self.text.count("SetShellVarContext current"), 3)

    def test_desktop_and_start_menu_shortcuts_are_created(self) -> None:
        self.assertIn("!insertmacro MUI_PAGE_COMPONENTS", self.text)
        self.assertIn('Section "主程序" SEC_MAIN', self.text)
        self.assertIn("SectionIn RO", self.text)
        self.assertIn('Section "创建桌面快捷方式" SEC_DESKTOP', self.text)
        self.assertIn(
            'CreateShortcut "$SMPROGRAMS\\${ShortcutName}" "$INSTDIR\\tianruo-desktop.exe" "" "$INSTDIR\\tianruo-ocr.ico" 0',
            self.text,
        )
        self.assertIn(
            'CreateShortcut "$DESKTOP\\${ShortcutName}" "$INSTDIR\\tianruo-desktop.exe" "" "$INSTDIR\\tianruo-ocr.ico" 0',
            self.text,
        )

    def test_shortcuts_are_verified_and_finish_page_can_launch_app(self) -> None:
        self.assertIn('!define MUI_FINISHPAGE_RUN "$INSTDIR\\tianruo-desktop.exe"', self.text)
        self.assertIn('${If} ${FileExists} "$SMPROGRAMS\\${ShortcutName}"', self.text)
        self.assertIn('${If} ${FileExists} "$DESKTOP\\${ShortcutName}"', self.text)
        self.assertEqual(self.text.count("IfSilent "), 2)

    def test_silent_upgrade_does_not_recreate_deleted_desktop_shortcut(self) -> None:
        self.assertIn('!include "Sections.nsh"', self.text)
        init = self.text.split("Function .onInit", 1)[1].split("FunctionEnd", 1)[0]
        self.assertIn('SetShellVarContext current', init)
        self.assertIn('${If} ${FileExists} "$INSTDIR\\Uninstall.exe"', init)
        self.assertIn('${IfNot} ${FileExists} "$DESKTOP\\${ShortcutName}"', init)
        self.assertIn("!insertmacro UnselectSection ${SEC_DESKTOP}", init)

    def test_uninstall_removes_new_and_legacy_shortcuts(self) -> None:
        uninstall = self.text.split('Section "Uninstall"', 1)[1]
        self.assertIn('Delete "$DESKTOP\\${ShortcutName}"', uninstall)
        self.assertIn('Delete "$SMPROGRAMS\\${ShortcutName}"', uninstall)
        self.assertIn('Delete "$SMPROGRAMS\\${UninstallShortcutName}"', uninstall)
        self.assertIn('Delete "$SMPROGRAMS\\TianruoOCR\\${LegacyShortcutName}"', uninstall)
        self.assertIn('Delete "$SMPROGRAMS\\TianruoOCR\\${LegacyUninstallShortcutName}"', uninstall)
        self.assertIn('RMDir "$SMPROGRAMS\\TianruoOCR"', uninstall)
        self.assertNotIn('RMDir /r "$SMPROGRAMS\\TianruoOCR"', uninstall)

    def test_install_cleans_legacy_start_menu_folder(self) -> None:
        self.assertIn('RMDir "$SMPROGRAMS\\TianruoOCR"', self.text)
        self.assertIn('Delete "$SMPROGRAMS\\TianruoOCR\\${LegacyShortcutName}"', self.text)
        self.assertIn('Delete "$SMPROGRAMS\\TianruoOCR\\${LegacyUninstallShortcutName}"', self.text)
        self.assertNotIn('RMDir /r "$SMPROGRAMS\\TianruoOCR"', self.text)
        self.assertNotIn('CreateShortcut "$SMPROGRAMS\\TianruoOCR\\', self.text)

    def test_referenced_installer_icon_exists(self) -> None:
        self.assertIn('!define IconFile "..\\apps\\desktop\\assets\\icon\\tianruo-ocr.ico"', self.text)
        self.assertTrue((ROOT / "apps" / "desktop" / "assets" / "icon" / "tianruo-ocr.ico").is_file())


if __name__ == "__main__":
    unittest.main()
