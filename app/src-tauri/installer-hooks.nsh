; Uninstalling keeps the downloaded flight data; say where it is.
; Silent and passive uninstalls, and updates, show nothing.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $PassiveMode <> 1
    SetShellVarContext current
    ${If} ${FileExists} "$LOCALAPPDATA\alg\cache.json"
      MessageBox MB_OK|MB_ICONINFORMATION "Downloaded flight data was kept in:$\n$\n$LOCALAPPDATA\alg$\n$\nDelete that folder if you no longer need it." /SD IDOK
    ${EndIf}
  ${EndIf}
!macroend
