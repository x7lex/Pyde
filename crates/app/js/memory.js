// Remembers the open folder between visits. A folder handle can only be kept in
// IndexedDB, not in localStorage.
const DB = "pyde";
const STORE = "memory";

function open() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

// Stores `value` under `key`, or forgets `key` when `value` is null.
export async function remember(key, value) {
  const db = await open();
  await new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, "readwrite");
    if (value == null) tx.objectStore(STORE).delete(key);
    else tx.objectStore(STORE).put(value, key);
    tx.oncomplete = resolve;
    tx.onerror = () => reject(tx.error);
  });
  db.close();
}

export async function recall(key) {
  const db = await open();
  const value = await new Promise((resolve, reject) => {
    const request = db.transaction(STORE).objectStore(STORE).get(key);
    request.onsuccess = () => resolve(request.result ?? null);
    request.onerror = () => reject(request.error);
  });
  db.close();
  return value;
}

// "granted", "prompt" or "denied". With `ask`, a prompt is shown, which needs
// a click to be allowed.
export async function permission(handle, ask) {
  const mode = { mode: "readwrite" };
  let state = await handle.queryPermission(mode);
  if (state === "prompt" && ask) state = await handle.requestPermission(mode);
  return state;
}
