// Takes the place of `resources/testharnessreport.js`, which every web platform test loads.
// `crates/engine/examples/web_platform_tests.rs` reads what this writes.
// The braces keep the names away from the ones of a test.
{
  const RESULTS = ["PASS", "FAIL", "TIMEOUT", "NOTRUN", "PRECONDITION_FAILED"];
  add_completion_callback((tests, { status, message }) => {
    const oneLine = (text) => (text ?? "").replace(/\s+/g, " ");
    const lines = tests.map(
      (test) => `${RESULTS[test.status]}\t${oneLine(test.name)}\t${oneLine(test.message)}`,
    );
    if (status !== 0) lines.push(`ERROR\t${status}\t${oneLine(message)}`);
    console.log("results of the tests: " + lines.join("\n"));
  });
}
