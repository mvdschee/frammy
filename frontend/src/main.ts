import { createApp } from "vue";
import App from "./App.vue";
import { installPlugins } from "./app/plugins";
import "./app/scss/style.scss";

const app = createApp(App);
installPlugins(app);
app.mount("#app");
