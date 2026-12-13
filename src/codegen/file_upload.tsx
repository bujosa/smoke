
function __ae_FileUpload({ styles, label, accept, disabled, controlId, onUpload, onError }: {
  styles: typeof __ae_baseStyles; label: string; accept: string; disabled: boolean; controlId?: string;
  onUpload?: (url: string) => unknown; onError: (message: string) => unknown;
}) {
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const pick = async () => {
    if (pending.current || disabled) return;
    pending.current = true;
    setBusy(true);
    Keyboard.dismiss();
    try {
      const picker = __ae_optMod("expo-document-picker");
      if (!picker?.getDocumentAsync) throw new Error("Selector de archivos no disponible.");
      const types = __ae_fileTypes(accept);
      // Extension filters have no direct equivalent in native pickers.
      const type = types.length && types.every(t => t.includes("/") && t !== "*/*") ? types : "*/*";
      const result = await picker.getDocumentAsync({ type, multiple: false, copyToCacheDirectory: true });
      if (result.canceled) return;
      const asset = result.assets?.[0];
      if (!asset?.uri) throw new Error("No se pudo leer el archivo.");
      const file = {
        uri: asset.uri, name: asset.name || "upload.bin",
        type: asset.mimeType || "application/octet-stream", size: asset.size
      };
      const url = await __ae_sendFile(AETHER_API_URL, file, accept, __aeAuthToken);
      await onUpload?.(url);
    } catch (error) {
      await onError(error instanceof Error ? error.message : __AE_NET_ERR);
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return (
    <Pressable testID={controlId} accessibilityRole="button" accessibilityLabel={label}
      accessibilityState={{ disabled: disabled || busy, busy }}
      disabled={disabled || busy} style={styles.fileUpload} onPress={pick}>
      {busy && <ActivityIndicator />}
      <Text style={styles.fileUploadText}>{label}</Text>
    </Pressable>
  );
}
