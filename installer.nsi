; ==============================================================================
; isolmaSS NSIS Installer Script
; Produces: target\release\isolmass-setup.exe (Budget: <= 3 MB)
; ==============================================================================

!define PRODUCT_NAME "isolmaSS"
!ifndef PRODUCT_VERSION
  !error "PRODUCT_VERSION must be supplied by package.bat"
!endif
!ifndef PRODUCT_EXE_SOURCE
  !define PRODUCT_EXE_SOURCE "target\release\isolmass.exe"
!endif
!ifndef PRODUCT_OUTPUT
  !define PRODUCT_OUTPUT "target\release\isolmass-setup.exe"
!endif
!define PRODUCT_PUBLISHER "isolmaSS"
!define PRODUCT_WEB_SITE "https://github.com/isolmaz/isolmaSS-app"
!define PRODUCT_DIR_REGKEY "Software\Microsoft\Windows\CurrentVersion\App Paths\isolmass.exe"
!define PRODUCT_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
!define PRODUCT_UNINST_ROOT_KEY "HKCU"

RequestExecutionLevel user
ManifestDPIAware true
ManifestSupportedOS all
SetFont "Segoe UI" 10
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "WinVer.nsh"
!include "WordFunc.nsh"
!include "x64.nsh"

Var Activated
Var HadPrevious
Var IsUpdate
Var WaitPid
Var ProcessHandle
Var WaitResult
Var PreviousVersion
Var RestoreFailed
Var WasRunning
Var FailureText

; MUI Configuration
!define MUI_ABORTWARNING
!define MUI_BGCOLOR "FFFFFF"
!define MUI_TEXTCOLOR "1A1A1A"
!define MUI_WELCOMEPAGE_TITLE "$(WelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(WelcomeText)"
!define MUI_WELCOMEFINISHPAGE_BITMAP "resources\installer-welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "resources\installer-welcome.bmp"
!define MUI_ICON "resources\app.ico"
!define MUI_UNICON "resources\app.ico"

; Pages
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\isolmass.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(LaunchText)"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Setup follows the system display language; English is the fallback.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

BrandingText "$(Branding)"

LangString Branding ${LANG_ENGLISH} "isolmaSS | Capture. Annotate. Done."
LangString Branding ${LANG_TURKISH} "isolmaSS | Yakala. Düzenle. Bitti."

LangString WelcomeTitle ${LANG_ENGLISH} "A clearer way to capture"
LangString WelcomeTitle ${LANG_TURKISH} "Ekran görüntüsü almanın daha net bir yolu"
LangString WelcomeText ${LANG_ENGLISH} "Capture, annotate, and save in a few keystrokes.$\r$\n$\r$\nScreenshots stay local until you choose Upload and finish pairing your own Cloudflare account."
LangString WelcomeText ${LANG_TURKISH} "Birkaç tuş vuruşuyla ekran görüntüsü alın, düzenleyin ve kaydedin.$\r$\n$\r$\nEkran görüntüleri, Yükle'yi seçip kendi Cloudflare hesabınızı bağlayana kadar bilgisayarınızda kalır."
LangString LaunchText ${LANG_ENGLISH} "Launch isolmaSS now"
LangString LaunchText ${LANG_TURKISH} "isolmaSS'i şimdi başlat"
LangString ErrWaitPid ${LANG_ENGLISH} "The process identifier is invalid. Run setup again without a custom WAITPID argument."
LangString ErrWaitPid ${LANG_TURKISH} "İşlem tanımlayıcısı geçersiz. Kurulumu özel bir WAITPID bağımsız değişkeni olmadan yeniden çalıştırın."
LangString ErrCloseUnverified ${LANG_ENGLISH} "Setup could not verify that isolmaSS has closed. Close the application and retry. No installed files were changed."
LangString ErrCloseUnverified ${LANG_TURKISH} "Kurulum, isolmaSS'in kapandığını doğrulayamadı. Uygulamayı kapatıp yeniden deneyin. Kurulu dosyalarda değişiklik yapılmadı."
LangString ErrCloseBusy ${LANG_ENGLISH} "isolmaSS did not close in time. Finish your capture and close it, then try again. No installed files were changed."
LangString ErrCloseBusy ${LANG_TURKISH} "isolmaSS zamanında kapanmadı. Ekran görüntüsü almayı bitirip uygulamayı kapatın, ardından yeniden deneyin. Kurulu dosyalarda değişiklik yapılmadı."
LangString ErrWindows ${LANG_ENGLISH} "isolmaSS needs 64-bit Windows 10 version 1809 or later, or Windows 11. On an Arm-based PC it needs Windows 11."
LangString ErrWindows ${LANG_TURKISH} "isolmaSS için 64 bit Windows 10 sürüm 1809 veya sonrası ya da Windows 11 gerekir. Arm tabanlı bilgisayarlarda Windows 11 gerekir."
LangString DowngradePrompt ${LANG_ENGLISH} "isolmaSS $PreviousVersion is installed. It is newer than the version in this setup (${PRODUCT_VERSION}).$\r$\n$\r$\nReplace it with the older version?"
LangString DowngradePrompt ${LANG_TURKISH} "isolmaSS $PreviousVersion kurulu. Bu sürüm, bu kurulumdaki sürümden (${PRODUCT_VERSION}) daha yeni.$\r$\n$\r$\nEski sürümle değiştirilsin mi?"
LangString ErrDowngrade ${LANG_ENGLISH} "A newer version of isolmaSS is installed. It was kept."
LangString ErrDowngrade ${LANG_TURKISH} "isolmaSS'in daha yeni bir sürümü kurulu. Kurulu sürüm korundu."
LangString ErrStage ${LANG_ENGLISH} "The new application could not be staged. The installed version was kept."
LangString ErrStage ${LANG_TURKISH} "Yeni uygulama hazırlanamadı. Kurulu sürüm korundu."
LangString ErrBackupKept ${LANG_ENGLISH} "An earlier setup was interrupted, and the installed isolmaSS does not pass its startup check. Setup kept both copies in $INSTDIR: isolmass.exe and isolmass.previous.exe.$\r$\n$\r$\nUninstall isolmaSS, keeping your settings, and then install it again."
LangString ErrBackupKept ${LANG_TURKISH} "Önceki bir kurulum yarıda kalmış ve kurulu isolmaSS başlangıç denetiminden geçemiyor. Kurulum, $INSTDIR klasöründeki iki kopyayı da korudu: isolmass.exe ve isolmass.previous.exe.$\r$\n$\r$\nAyarlarınızı koruyarak isolmaSS'i kaldırın, ardından yeniden kurun."
LangString ErrBackupInUse ${LANG_ENGLISH} "Older copies of isolmaSS are still running, for example with a pinned screenshot. Close them and try again. The installed version was kept."
LangString ErrBackupInUse ${LANG_TURKISH} "isolmaSS'in eski kopyaları hâlâ çalışıyor; örneğin ekrana sabitlenmiş bir görüntü açık olabilir. Bunları kapatıp yeniden deneyin. Kurulu sürüm korundu."
LangString ErrInUse ${LANG_ENGLISH} "isolmaSS is still in use. Close it and retry. The installed version was kept."
LangString ErrInUse ${LANG_TURKISH} "isolmaSS hâlâ kullanımda. Uygulamayı kapatıp yeniden deneyin. Kurulu sürüm korundu."
LangString ErrActivate ${LANG_ENGLISH} "Setup could not activate the new version."
LangString ErrActivate ${LANG_TURKISH} "Kurulum yeni sürümü etkinleştiremedi."
LangString ErrSupportFiles ${LANG_ENGLISH} "Setup could not write the support files or shortcuts. Retry setup after checking folder access."
LangString ErrSupportFiles ${LANG_TURKISH} "Kurulum destek dosyalarını veya kısayolları yazamadı. Klasör erişimini kontrol edip kurulumu yeniden deneyin."
LangString ErrWebsiteShortcut ${LANG_ENGLISH} "Setup could not write the website shortcut. Retry setup after checking folder access."
LangString ErrWebsiteShortcut ${LANG_TURKISH} "Kurulum web sitesi kısayolunu yazamadı. Klasör erişimini kontrol edip kurulumu yeniden deneyin."
LangString ErrUninstaller ${LANG_ENGLISH} "Setup could not write the uninstaller. Retry setup after checking folder access."
LangString ErrUninstaller ${LANG_TURKISH} "Kurulum, kaldırma programını yazamadı. Klasör erişimini kontrol edip kurulumu yeniden deneyin."
LangString ErrRegistration ${LANG_ENGLISH} "Setup could not finish registration. Retry setup to repair the application entry."
LangString ErrRegistration ${LANG_TURKISH} "Kurulum kaydı tamamlayamadı. Uygulama girdisini onarmak için kurulumu yeniden deneyin."
LangString ErrHealthCheck ${LANG_ENGLISH} "The new version failed its startup check."
LangString ErrHealthCheck ${LANG_TURKISH} "Yeni sürüm başlangıç denetiminden geçemedi."
LangString ErrStartUpdated ${LANG_ENGLISH} "The new version could not start."
LangString ErrStartUpdated ${LANG_TURKISH} "Yeni sürüm başlatılamadı."
LangString ErrTrayUpdated ${LANG_ENGLISH} "The new version did not appear in the notification area."
LangString ErrTrayUpdated ${LANG_TURKISH} "Yeni sürüm bildirim alanında görünmedi."
LangString Restored ${LANG_ENGLISH} "The previous version was restored."
LangString Restored ${LANG_TURKISH} "Önceki sürüm geri yüklendi."
LangString ErrRestoreFailed ${LANG_ENGLISH} "The previous version could not be restored automatically. It remains at $INSTDIR\isolmass.previous.exe. Close isolmaSS and run setup again."
LangString ErrRestoreFailed ${LANG_TURKISH} "Önceki sürüm otomatik olarak geri yüklenemedi. $INSTDIR\isolmass.previous.exe konumunda duruyor. isolmaSS'i kapatıp kurulumu yeniden çalıştırın."
LangString UpdateFailed ${LANG_ENGLISH} "isolmaSS could not be updated."
LangString UpdateFailed ${LANG_TURKISH} "isolmaSS güncellenemedi."
LangString ErrUninstallBusy ${LANG_ENGLISH} "isolmaSS could not be removed because it is still running. Close it, including pinned screenshots, and retry. Its registration and shortcuts were kept."
LangString ErrUninstallBusy ${LANG_TURKISH} "isolmaSS hâlâ çalıştığı için kaldırılamadı. Ekrana sabitlenmiş görüntüler dahil uygulamayı kapatıp yeniden deneyin. Kaydı ve kısayolları korundu."
LangString RemoveDataPrompt ${LANG_ENGLISH} "Also remove your isolmaSS settings, Cloudflare connection keys and logs? Saved screenshots stay on this PC.$\r$\n$\r$\nExisting links stay online until they expire: the Worker in your Cloudflare account and its images are not affected. To manage them later, install isolmaSS again and connect to the same Worker. To take everything offline, delete the Worker (isolmass-share-...) under Workers & Pages in the Cloudflare dashboard."
LangString RemoveDataPrompt ${LANG_TURKISH} "isolmaSS ayarlarınız, Cloudflare bağlantı anahtarlarınız ve günlükleri de kaldırılsın mı? Kaydettiğiniz ekran görüntüleri bu bilgisayarda kalır.$\r$\n$\r$\nMevcut bağlantılar süreleri dolana kadar açık kalır: Cloudflare hesabınızdaki Worker ve görselleri bundan etkilenmez. Bunları sonra yönetmek için isolmaSS'i yeniden kurup aynı Worker'a bağlanın. Her şeyi yayından kaldırmak için Cloudflare panelinde Workers & Pages altından Worker'ı (isolmass-share-...) silin."

; VIProductVersion requires exactly four numeric parts; the trailing ".0" is
; padding only. String versions below match the executable's three-part form.
VIProductVersion "${PRODUCT_VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${PRODUCT_VERSION}"
VIAddVersionKey /LANG=1033 "FileVersion" "${PRODUCT_VERSION}"
VIAddVersionKey /LANG=1033 "FileDescription" "isolmaSS Setup"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright (c) 2026 isolmaSS contributors"
Name "${PRODUCT_NAME} ${PRODUCT_VERSION}"
OutFile "${PRODUCT_OUTPUT}"
InstallDir "$LOCALAPPDATA\isolmaSS"
InstallDirRegKey HKCU "${PRODUCT_DIR_REGKEY}" ""
ShowInstDetails show
ShowUnInstDetails show

; Stops setup: rolls back, tells the user why and leaves CODE as the exit code.
!macro Fail CODE TEXT
  StrCpy $FailureText "${TEXT}"
  SetErrorLevel ${CODE}
  !ifdef __UNINSTALL__
    Call un.Fail
  !else
    Call Fail
  !endif
!macroend
!define Fail "!insertmacro Fail"

Function Fail
  Call RollBack
  MessageBox MB_ICONSTOP|MB_OK "$FailureText" /SD IDOK
  Abort
FunctionEnd

Function un.Fail
  MessageBox MB_ICONSTOP|MB_OK "$FailureText" /SD IDOK
  Abort
FunctionEnd

; Puts the previous executable back until the new one is confirmed. A second call changes nothing.
Function RollBack
  ${If} $Activated == "1"
    StrCpy $Activated "0"
    Delete "$INSTDIR\isolmass.exe"
  ${EndIf}
  Delete "$INSTDIR\isolmass.new.exe"
  ${If} $HadPrevious == "1"
    StrCpy $HadPrevious "0"
    ClearErrors
    Rename "$INSTDIR\isolmass.previous.exe" "$INSTDIR\isolmass.exe"
    ${If} ${Errors}
      StrCpy $RestoreFailed "1"
      StrCpy $FailureText "$FailureText$\r$\n$\r$\n$(ErrRestoreFailed)"
    ${Else}
      StrCpy $FailureText "$FailureText$\r$\n$\r$\n$(Restored)"
      ${If} $PreviousVersion != ""
        WriteRegStr HKCU "${PRODUCT_UNINST_KEY}" "DisplayVersion" "$PreviousVersion"
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

; Frees the name isolmass.previous.exe; the error flag tells that it could not. Windows renames a
; running executable but does not delete it, so a copy that still runs, such as a separately started
; capture with an open pin, is set aside for a later setup or the uninstaller to delete.
Function RemoveBackup
  Delete "$INSTDIR\isolmass.stale.exe"
  ClearErrors
  Delete "$INSTDIR\isolmass.previous.exe"
  ${If} ${Errors}
    Rename "$INSTDIR\isolmass.previous.exe" "$INSTDIR\isolmass.stale.exe"
  ${EndIf}
FunctionEnd

!macro WaitForApplication PREFIX
Function ${PREFIX}WaitForApplication
  StrCpy $WaitPid ""
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/WAITPID=" $WaitPid
  ${If} $WaitPid == ""
    FindWindow $R2 "isolmaSS_TrayClass"
    ${If} $R2 != 0
      StrCpy $WasRunning "1"
      System::Call 'user32::GetWindowThreadProcessId(p $R2, *i .r3)'
      StrCpy $WaitPid $3
      ; Request graceful exit. The app defers exit while a capture/settings session is open.
      System::Call 'user32::PostMessageW(p $R2, i 0x0010, p 0, p 0)'
    ${EndIf}
  ${EndIf}
  ${If} $WaitPid != ""
    IntOp $WaitPid $WaitPid + 0
    ${If} $WaitPid <= 0
      ${Fail} 2 "$(ErrWaitPid)"
    ${EndIf}
    System::Call 'kernel32::OpenProcess(i 0x100000, i 0, i $WaitPid) p .r4 ?e'
    Pop $5
    StrCpy $ProcessHandle $4
    ${If} $ProcessHandle == 0
      ${If} $5 != 87
        ${Fail} 2 "$(ErrCloseUnverified)"
      ${EndIf}
    ${EndIf}
    ${If} $ProcessHandle != 0
      ; For an update the app is already quitting, and nobody waits at a window: allow 10 minutes.
      StrCpy $R3 30000
      ${If} $IsUpdate == "1"
        StrCpy $R3 600000
      ${EndIf}
      System::Call 'kernel32::WaitForSingleObject(p r4, i R3) i .r5'
      StrCpy $WaitResult $5
      System::Call 'kernel32::CloseHandle(p r4)'
      ${If} $WaitResult != 0
        ${Fail} 2 "$(ErrCloseBusy)"
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd
!macroend
!insertmacro WaitForApplication ""
!insertmacro WaitForApplication "un."

Function .onInit
  StrCpy $Activated "0"
  StrCpy $HadPrevious "0"
  StrCpy $IsUpdate "0"
  StrCpy $WasRunning "0"
  StrCpy $RestoreFailed "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $IsUpdate "1"
    ; The app that starts an update quits for it.
    StrCpy $WasRunning "1"
  ${EndIf}
  ; The app uses dark-mode functions that Windows 10 1809 introduced. On Arm, x64 programs run
  ; from Windows 11 on.
  ${If} ${IsNativeAMD64}
    StrCpy $R1 17763
  ${ElseIf} ${IsNativeARM64}
    StrCpy $R1 22000
  ${Else}
    StrCpy $R1 ""
  ${EndIf}
  ${If} $R1 == ""
  ${OrIfNot} ${AtLeastBuild} $R1
    StrCpy $FailureText "$(ErrWindows)"
    MessageBox MB_ICONSTOP|MB_OK "$FailureText" /SD IDOK
    SetErrorLevel 9
    ; NSIS does not call it for an Abort in .onInit.
    Call .onInstFailed
    Abort
  ${EndIf}
FunctionEnd

Section "MainSection" SEC01
  ; An interrupted setup can leave the installed version only as its backup.
  ${If} ${FileExists} "$INSTDIR\isolmass.previous.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\isolmass.exe"
    ClearErrors
    Rename "$INSTDIR\isolmass.previous.exe" "$INSTDIR\isolmass.exe"
    ${If} ${Errors}
      ${Fail} 4 "$(ErrRestoreFailed)"
    ${EndIf}
  ${EndIf}

  ClearErrors
  GetDLLVersion "$INSTDIR\isolmass.exe" $R0 $R1
  ${If} ${Errors}
    StrCpy $PreviousVersion ""
  ${Else}
    IntOp $R2 $R0 / 0x10000
    IntOp $R3 $R0 & 0xFFFF
    IntOp $R4 $R1 / 0x10000
    StrCpy $PreviousVersion "$R2.$R3.$R4"
    ${VersionCompare} "$PreviousVersion" "${PRODUCT_VERSION}" $R0
    ${If} $R0 == 1
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(DowngradePrompt)" /SD IDNO IDYES replace_newer
        StrCpy $FailureText "$(ErrDowngrade)"
        SetErrorLevel 10
        Abort
      replace_newer:
    ${EndIf}
  ${EndIf}

  ; Opening setup must not quit the app: that waits until the installation starts. It runs in a
  ; section for updates too, because NSIS reports a failure here through .onInstFailed.
  Call WaitForApplication

  ; A setup interrupted after activation leaves a backup beside the version that it activated.
  ${If} ${FileExists} "$INSTDIR\isolmass.previous.exe"
    ClearErrors
    ExecWait '"$INSTDIR\isolmass.exe" --health-check' $R7
    ${If} ${Errors}
    ${OrIf} $R7 != 0
      ${Fail} 4 "$(ErrBackupKept)"
    ${EndIf}
    Call RemoveBackup
    ${If} ${Errors}
      ${Fail} 4 "$(ErrBackupInUse)"
    ${EndIf}
  ${EndIf}

  SetOutPath "$INSTDIR"
  SetOverwrite on
  ; Stage first. A locked old executable must never leave a half-written installation.
  ClearErrors
  File /oname=isolmass.new.exe "${PRODUCT_EXE_SOURCE}"
  ${If} ${Errors}
    ${Fail} 3 "$(ErrStage)"
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\isolmass.exe"
    ClearErrors
    Rename "$INSTDIR\isolmass.exe" "$INSTDIR\isolmass.previous.exe"
    ${If} ${Errors}
      ${Fail} 4 "$(ErrInUse)"
    ${EndIf}
    StrCpy $HadPrevious "1"
  ${EndIf}
  ClearErrors
  Rename "$INSTDIR\isolmass.new.exe" "$INSTDIR\isolmass.exe"
  ${If} ${Errors}
    ${Fail} 5 "$(ErrActivate)"
  ${EndIf}
  StrCpy $Activated "1"
  ClearErrors
  File "LICENSE"
  File "THIRD_PARTY_NOTICES.md"

  ; Start Menu Shortcuts
  CreateDirectory "$SMPROGRAMS\isolmaSS"
  CreateShortcut "$SMPROGRAMS\isolmaSS\isolmaSS.lnk" "$INSTDIR\isolmass.exe"
  CreateShortcut "$SMPROGRAMS\isolmaSS\Uninstall.lnk" "$INSTDIR\uninstall.exe"
  ${If} ${Errors}
    ${Fail} 7 "$(ErrSupportFiles)"
  ${EndIf}
SectionEnd

Section -AdditionalIcons
  ClearErrors
  WriteIniStr "$INSTDIR\${PRODUCT_NAME}.url" "InternetShortcut" "URL" "${PRODUCT_WEB_SITE}"
  CreateShortcut "$SMPROGRAMS\isolmaSS\Website.lnk" "$INSTDIR\${PRODUCT_NAME}.url"
  ${If} ${Errors}
    ${Fail} 7 "$(ErrWebsiteShortcut)"
  ${EndIf}
SectionEnd

Section -Post
  ClearErrors
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ${If} ${Errors}
    ${Fail} 7 "$(ErrUninstaller)"
  ${EndIf}
  WriteRegStr HKCU "${PRODUCT_DIR_REGKEY}" "" "$INSTDIR\isolmass.exe"
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "UninstallString" '$\"$INSTDIR\uninstall.exe$\"'
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "DisplayIcon" "$INSTDIR\isolmass.exe"
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "DisplayVersion" "${PRODUCT_VERSION}"
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegStr ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegDWORD ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "NoModify" 1
  WriteRegDWORD ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "NoRepair" 1

  ${If} ${Errors}
    ${Fail} 7 "$(ErrRegistration)"
  ${EndIf}
  ; Prove the installed executable can initialize its tray and shortcut before
  ; deleting the rollback copy. Silent mode is never evidence of startup success.
  ${If} $HadPrevious == "1"
  ${OrIf} $IsUpdate == "1"
    ClearErrors
    ExecWait '"$INSTDIR\isolmass.exe" --health-check' $R7
    ${If} ${Errors}
    ${OrIf} $R7 != 0
      ${Fail} 8 "$(ErrHealthCheck)"
    ${EndIf}
  ${EndIf}
  ; A silent run starts the app that quit for it. In an interactive run the finish page does,
  ; unless the user clears its box.
  ${If} ${Silent}
  ${AndIf} $WasRunning == "1"
    ClearErrors
    Exec '"$INSTDIR\isolmass.exe"'
    ${If} ${Errors}
      ${Fail} 8 "$(ErrStartUpdated)"
    ${EndIf}
    StrCpy $R9 0
  wait_for_tray:
    FindWindow $R8 "isolmaSS_TrayClass"
    ${If} $R8 == 0
      Sleep 200
      IntOp $R9 $R9 + 1
      ${If} $R9 < 50
        Goto wait_for_tray
      ${EndIf}
      ${Fail} 8 "$(ErrTrayUpdated)"
    ${EndIf}
  ${EndIf}
  StrCpy $Activated "0"
  StrCpy $HadPrevious "0"
  Call RemoveBackup
  ; Settings > Apps shows this size (in KB); measured once the rollback copy is gone.
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}" "EstimatedSize" $0
SectionEnd

Function .onInstFailed
  ; NSIS can also stop by itself, for example when the user gives up on a file it cannot write.
  Call RollBack
  ${If} $IsUpdate == "1"
  ${AndIf} ${Silent}
    ; Without /SD this appears in a silent run too: the user waits for the app to come back.
    MessageBox MB_ICONSTOP|MB_OK|MB_SETFOREGROUND|MB_TOPMOST "$(UpdateFailed)$\r$\n$\r$\n$FailureText"
  ${EndIf}
  ; The app quit for this run. Start the version in place again, whether it was rolled back
  ; or never replaced, but not a new build that stays because its rollback failed.
  ${If} $WasRunning == "1"
  ${AndIf} $RestoreFailed == "0"
    FindWindow $0 "isolmaSS_TrayClass"
    ${If} $0 == 0
    ${AndIf} ${FileExists} "$INSTDIR\isolmass.exe"
      Exec '"$INSTDIR\isolmass.exe"'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section Uninstall
  ; Closing waits until the user confirmed the uninstall, not when the wizard opens.
  Call un.WaitForApplication
  ClearErrors
  Delete "$INSTDIR\isolmass.stale.exe"
  Delete "$INSTDIR\isolmass.previous.exe"
  Delete "$INSTDIR\isolmass.exe"
  ${If} ${Errors}
    ${Fail} 6 "$(ErrUninstallBusy)"
  ${EndIf}
  Delete "$INSTDIR\isolmass.new.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\${PRODUCT_NAME}.url"
  Delete "$INSTDIR\uninstall.exe"

  Delete "$SMPROGRAMS\isolmaSS\Website.lnk"
  Delete "$SMPROGRAMS\isolmaSS\Uninstall.lnk"
  Delete "$SMPROGRAMS\isolmaSS\isolmaSS.lnk"
  RMDir "$SMPROGRAMS\isolmaSS"

  ; The app keeps its data in fixed folders, which can differ from a custom install folder.
  ; Remove only explicit paths; $INSTDIR is never removed recursively.
  RMDir /r "$LOCALAPPDATA\isolmaSS\updates"
  ; A crash can leave copies of screenshots here.
  RMDir /r "$TEMP\isolmaSS\upload"
  RMDir /r "$TEMP\isolmaSS\drag"
  RMDir "$TEMP\isolmaSS"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(RemoveDataPrompt)" /SD IDNO IDNO keep_data
    Delete "$LOCALAPPDATA\isolmaSS\cloud-credentials.bin"
    RMDir /r "$LOCALAPPDATA\isolmaSS\logs"
    RMDir /r "$APPDATA\isolmaSS"
  keep_data:
  RMDir "$INSTDIR"
  RMDir "$LOCALAPPDATA\isolmaSS"

  DeleteRegKey ${PRODUCT_UNINST_ROOT_KEY} "${PRODUCT_UNINST_KEY}"
  DeleteRegKey HKCU "${PRODUCT_DIR_REGKEY}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "isolmaSS"
  SetAutoClose true
SectionEnd
