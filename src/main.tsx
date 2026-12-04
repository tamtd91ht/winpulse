import { render } from "preact";
import { App } from "./App";
import { wireCompress } from "./Compress";
import { init, showToast } from "./store";
import "./styles.css";

render(<App />, document.getElementById("app")!);
init()
  .then(wireCompress)
  .catch((e) => showToast(String(e), "error"));
