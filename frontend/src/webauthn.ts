// WebAuthn (Passkeys / FIDO2) base64url <-> ArrayBuffer helpers for webauthn-rs

export function isWebAuthnSupported(): boolean {
  return (
    typeof window !== 'undefined' &&
    window.isSecureContext &&
    typeof window.PublicKeyCredential !== 'undefined' &&
    typeof navigator !== 'undefined' &&
    !!navigator.credentials
  );
}

export function base64urlToBuffer(b64url: string): ArrayBuffer {
  const padding = '='.repeat((4 - (b64url.length % 4)) % 4);
  const base64 = (b64url + padding).replace(/-/g, '+').replace(/_/g, '/');
  const raw = window.atob(base64);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) {
    bytes[i] = raw.charCodeAt(i);
  }
  return bytes.buffer;
}

export function bufferToBase64url(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  let binary = '';
  for (let i = 0; i < bytes.byteLength; i++) {
    binary += String.fromCharCode(bytes[i]);
  }
  return window.btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export async function createPasskeyCredential(serverOptions: any): Promise<Record<string, unknown>> {
  const pk = serverOptions.publicKey;
  const publicKey: PublicKeyCredentialCreationOptions = {
    ...pk,
    challenge: base64urlToBuffer(pk.challenge),
    user: {
      ...pk.user,
      id: base64urlToBuffer(pk.user.id),
    },
    excludeCredentials: Array.isArray(pk.excludeCredentials)
      ? // eslint-disable-next-line @typescript-eslint/no-explicit-any
        pk.excludeCredentials.map((c: any) => ({
          ...c,
          id: base64urlToBuffer(c.id),
        }))
      : undefined,
  };

  const cred = (await navigator.credentials.create({ publicKey })) as PublicKeyCredential | null;
  if (!cred) {
    throw new Error("Enregistrement annulé par l'utilisateur.");
  }

  const resp = cred.response as AuthenticatorAttestationResponse;
  const transports =
    typeof resp.getTransports === 'function' ? resp.getTransports() : undefined;

  return {
    id: cred.id,
    rawId: bufferToBase64url(cred.rawId),
    type: cred.type,
    response: {
      attestationObject: bufferToBase64url(resp.attestationObject),
      clientDataJSON: bufferToBase64url(resp.clientDataJSON),
      ...(transports ? { transports } : {}),
    },
  };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export async function getPasskeyCredential(serverOptions: any): Promise<Record<string, unknown>> {
  const pk = serverOptions.publicKey;
  const publicKey: PublicKeyCredentialRequestOptions = {
    ...pk,
    challenge: base64urlToBuffer(pk.challenge),
    allowCredentials: Array.isArray(pk.allowCredentials)
      ? // eslint-disable-next-line @typescript-eslint/no-explicit-any
        pk.allowCredentials.map((c: any) => ({
          ...c,
          id: base64urlToBuffer(c.id),
        }))
      : undefined,
  };

  const cred = (await navigator.credentials.get({ publicKey })) as PublicKeyCredential | null;
  if (!cred) {
    throw new Error("Authentification annulée par l'utilisateur.");
  }

  const resp = cred.response as AuthenticatorAssertionResponse;
  return {
    id: cred.id,
    rawId: bufferToBase64url(cred.rawId),
    type: cred.type,
    response: {
      authenticatorData: bufferToBase64url(resp.authenticatorData),
      clientDataJSON: bufferToBase64url(resp.clientDataJSON),
      signature: bufferToBase64url(resp.signature),
      userHandle: resp.userHandle ? bufferToBase64url(resp.userHandle) : null,
    },
  };
}
