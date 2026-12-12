import { describe, expect, it } from "vitest";
import { ApiError } from "./api";
import { answerAt, notCompleted, notFinished, serviceSaid } from "./finish";

const at = (path: string) => {
  const url = new URL(path, "http://192.0.2.7:7878");
  return answerAt({ pathname: url.pathname, search: url.search });
};

describe("the page a service sends a sign-in back to", () => {
  it("takes the code and the state, or the service's error and the state", () => {
    expect(at("/accounts/finish?code=made-up%2Bcode&state=check.aHR0cDovLzE5Mi4wLjIuNw")).toEqual({
      state: "check.aHR0cDovLzE5Mi4wLjIuNw",
      code: "made-up+code",
    });
    expect(at("/accounts/finish?error=access_denied&state=check")).toEqual({ state: "check", error: "access_denied" });
  });

  it("is no answer anywhere else", () => {
    expect(at("/?code=made-up&state=check")).toBeUndefined();
    expect(at("/accounts/finish/?code=made-up&state=check")).toBeUndefined();
  });

  it("calls an address without the state, or with both or none of a code and an error, incomplete", () => {
    expect(at("/accounts/finish?code=made-up")).toBe("incomplete");
    expect(at("/accounts/finish?state=check")).toBe("incomplete");
    expect(at("/accounts/finish?code=made-up&error=access_denied&state=check")).toBe("incomplete");
    expect(at("/accounts/finish?code=made-up&state=")).toBe("incomplete");
  });

  it("says in plain words why a sign-in was not completed", () => {
    expect(serviceSaid("access_denied")).toContain("You did not agree");
    expect(serviceSaid("server_error")).toContain("“server_error”");
    expect(notCompleted(new ApiError("conflict", "no sign-in waits", "not-begun"))).toContain("This sign-in is over");
    expect(notCompleted(new ApiError("conflict", "answered", "answered"))).toContain("another answer");
    expect(notCompleted(new ApiError("permission", "the caller may not", "not-permitted"))).toBe(
      "Only an administrator signs accounts in.",
    );
    expect(notCompleted(new ApiError("permission", "the app was removed", "refused-by-service"))).toBe(
      "The service refused the sign-in: the app was removed.",
    );
    expect(notFinished(new ApiError("validation", "not the answer", "not-the-answer"))).toContain(
      "copy the whole address",
    );
    expect(notFinished(new ApiError("conflict", "answered", "answered"))).toContain("another answer");
  });
});
