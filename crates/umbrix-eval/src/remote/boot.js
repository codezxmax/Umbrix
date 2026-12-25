const { readSync } = require("node:fs");
const read = (count) => {
  const data = Buffer.alloc(count);
  for (let done = 0; done < count; ) {
    const got = readSync(0, data, done, count - done, null);
    if (!got) process.exit(3);
    done += got;
  }
  return data;
};
const code = read(parseInt(read(8).toString(), 16)).toString();
// The name keeps this file out of the places shown in errors.
require("node:vm").compileFunction(code, ["require", "bring"], { filename: "node:umbrix" })(require, (place) => import(place));
