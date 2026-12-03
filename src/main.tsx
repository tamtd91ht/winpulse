import { render } from "preact";
import { App } from "./App";
import { init, showToast } from "./store";
import "./styles.css";

render(<App />, document.getElementById("app")!);
init().catch((e) => showToast(String(e), "error"));
