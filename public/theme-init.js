try {
  if (window.AndroidTheme && typeof window.AndroidTheme.getMonetColors === "function") {
    var c = window.AndroidTheme.getMonetColors();
    if (c) window.__MONET_COLORS__ = JSON.parse(c);
  }
  var savedTheme = localStorage.getItem("vite-ui-theme");
  var prefersDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
  var isDark = savedTheme ? (savedTheme === "dark" || (savedTheme === "system" && prefersDark)) : true;
  if (savedTheme === "light" || (!isDark && savedTheme)) {
    document.documentElement.classList.remove("dark");
    document.documentElement.classList.add("light");
    document.documentElement.style.backgroundColor = "#f8fafc";
    document.documentElement.style.colorScheme = "light";
  } else {
    document.documentElement.classList.add("dark");
    document.documentElement.classList.remove("light");
    document.documentElement.style.backgroundColor = "#0a101d";
    document.documentElement.style.colorScheme = "dark";
  }
} catch (e) {}
