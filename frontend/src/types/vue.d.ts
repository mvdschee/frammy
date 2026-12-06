// Ambient declarations so tsc (not vue-tsc) accepts .vue imports; SFC
// internals are checked by the build, not here.
declare module "*.vue" {
    import type { DefineComponent } from "vue";
    const component: DefineComponent<Record<string, unknown>, Record<string, unknown>, unknown>;
    export default component;
}
