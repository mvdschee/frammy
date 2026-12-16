import { createApp } from "vue";
import App from "./App.vue";
import { installPlugins } from "./app/plugins";
import "./app/scss/style.scss";

// iOS standalone (home-screen) PWAs report 100dvh one status-bar inset short
// on cold start, leaving a gap at the bottom until the app is "docked" by an
// interaction. 100vh is the true screen height there; browser tabs keep dvh.
const iosStandalone = (navigator as Navigator & { standalone?: boolean }).standalone === true;
const displayStandalone =
    window.matchMedia("(display-mode: standalone)").matches || window.matchMedia("(display-mode: fullscreen)").matches;
if (iosStandalone || displayStandalone) {
    document.documentElement.style.setProperty("--app-height", "100vh");
}

const app = createApp(App);
installPlugins(app);
app.mount("#app");
