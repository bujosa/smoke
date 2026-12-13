type __ae_Tokens = {
  bg: string; surface: string; surface2: string; text: string; muted: string;
  accent: string; onAccent: string; border: string; borderStrong: string; dark: boolean;
  font: string; fontSize: number; titleSize: number; radius: number; spacing: number;
  motion: { effect?: string; duration?: number };
};

function __ae_family(name?: string) {
  if (!name || name === "system") return undefined;
  if (name === "serif") return Platform.OS === "ios" ? "Georgia" : "serif";
  if (name === "mono") return Platform.OS === "ios" ? "Menlo" : "monospace";
  return name;
}

type __ae_Theme = typeof DARK_THEME & Partial<__ae_Tokens> & { sheet?: typeof __ae_baseStyles };

// Once per declaration, never during a render or an animation tick.
function __ae_design(values: __ae_Tokens): __ae_Theme {
  const base = values.dark ? DARK_THEME : FOCUS_THEME;
  const accent = { bg: values.accent, fg: values.onAccent };
  return {
    ...base, ...values, sheet: __ae_sheet(values),
    accentSoft: values.surface2,
    badges: { ...base.badges, accent, neutral: { bg: values.surface2, fg: values.muted } },
  };
}

function __ae_theme(name: string): __ae_Theme {
  if (name === "ocean") return OCEAN_THEME;
  if (name === "focus" || name === "store") return FOCUS_THEME;
  return __ae_themes.get(name) ?? DARK_THEME;
}

function __ae_Screen({ theme, toastMsg, setToastMsg, children }: React.PropsWithChildren<{
  theme: __ae_Theme; toastMsg: string; setToastMsg: (message: string) => void;
}>) {
  const styles = theme.sheet ?? __ae_baseStyles;
  const dark = theme.dark ?? (theme !== FOCUS_THEME);
  return (
    <SafeAreaProvider initialMetrics={initialWindowMetrics}>
      <SafeAreaView style={[styles.page, { backgroundColor: theme.bg }]}>
        <NativeStatusBar backgroundColor={theme.bg} barStyle={dark ? "light-content" : "dark-content"} />
        <ScrollView contentContainerStyle={[styles.scroll, theme === OCEAN_THEME && styles.oceanScroll]}
          automaticallyAdjustKeyboardInsets keyboardDismissMode="on-drag" keyboardShouldPersistTaps="handled">
          {children}
        </ScrollView>
        {toastMsg ? <Pressable accessibilityRole="alert" onPress={() => setToastMsg("")}
          style={[styles.toastBanner, { backgroundColor: theme.text }]}>
          <Text style={[styles.toastText, { color: theme.bg }]}>{toastMsg}</Text>
        </Pressable> : null}
      </SafeAreaView>
    </SafeAreaProvider>
  );
}
