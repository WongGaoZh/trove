import { describe, expect, it } from "vitest";
import { authModelFromValue, authValueFromModel } from "./configModels";

describe("auth configuration models", () => {
  it("round-trips an API key with header placement", () => {
    const model = authModelFromValue({
      type: "apikey",
      key: "X-API-Key",
      value: "secret",
      placement: "header",
    });

    expect(model).toMatchObject({
      type: "apikey",
      key: "X-API-Key",
      value: "secret",
      placement: "header",
    });
    expect(authValueFromModel(model)).toEqual({
      type: "apikey",
      key: "X-API-Key",
      value: "secret",
      placement: "header",
    });
  });

  it("round-trips an OAuth2 token reference", () => {
    const model = authModelFromValue({
      type: "oauth2",
      flow: "client_credentials",
      tokenConfig: {
        id: "accessToken",
        source: "access_token",
        placement: { header: "Authorization" },
      },
    });

    expect(model).toMatchObject({
      type: "oauth2",
      tokenConfigId: "accessToken",
      tokenSource: "access_token",
      tokenPlacement: "header",
      tokenHeader: "Authorization",
    });
    expect(authValueFromModel(model)).toEqual({
      type: "oauth2",
      flow: "client_credentials",
      tokenConfig: {
        id: "accessToken",
        source: "access_token",
        placement: { header: "Authorization" },
      },
    });
  });

  it("keeps an existing OAuth2 flow and unrelated fields when editing the token reference", () => {
    const model = authModelFromValue({
      type: "oauth2",
      flow: "authorization_code",
      scope: "read write",
      credentials: { clientId: "client" },
      tokenConfig: { id: "oldToken", placement: { header: "Authorization" } },
    });
    model.tokenConfigId = "newToken";

    expect(authValueFromModel(model)).toEqual({
      type: "oauth2",
      flow: "authorization_code",
      scope: "read write",
      credentials: { clientId: "client" },
      tokenConfig: {
        id: "newToken",
        source: "access_token",
        placement: { header: "Authorization" },
      },
    });
  });
});
