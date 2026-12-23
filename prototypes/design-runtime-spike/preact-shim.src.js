import * as Compat from 'preact/compat';

window.React = Compat;
window.ReactDOM = { render: Compat.render, flushSync: Compat.flushSync };
