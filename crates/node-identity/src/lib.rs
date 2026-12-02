//! Stable cryptographic identities for authorized DragonTrace infrastructure nodes.
//!
//! Node identity is completely independent of encounter tokens.
//! Only Ed25519 keypairs are used; private keys never leave the node.

use dragontrace_types::NodeId;
use ed25519_dalek::{Keypair, PublicKey, SecretKey, Signature, Signer, Verifier};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IdentityError {
    #[error("invalid public key")]
    InvalidPublicKey,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("signature verification failed")]
    VerificationFailed,
    #[error("serialization error: {0}")]
    Serialization(String),
}

/// A full node keypair. Private key material must be protected at rest.
pub struct NodeKeypair {
    keypair: Keypair,
}

impl Clone for NodeKeypair {
    fn clone(&self) -> Self {
        let secret = SecretKey::from_bytes(&self.keypair.secret.to_bytes())
            .expect("valid secret");
        let public = PublicKey::from(&secret);
        Self {
            keypair: Keypair { secret, public },
        }
    }
}

impl NodeKeypair {
    pub fn generate() -> Self {
        let mut csprng = OsRng {};
        let keypair = Keypair::generate(&mut csprng);
        Self { keypair }
    }

    pub fn from_bytes(seed: [u8; 32]) -> Self {
        let secret = SecretKey::from_bytes(&seed).expect("32-byte seed");
        let public = PublicKey::from(&secret);
        Self {
            keypair: Keypair { secret, public },
        }
    }

    pub fn node_id(&self) -> NodeId {
        NodeId::from_bytes(self.keypair.public.to_bytes())
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.keypair.public.to_bytes()
    }

    pub fn sign(&self, message: &[u8]) -> Signature {
        self.keypair.sign(message)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizedNode {
    pub node_id: NodeId,
    pub label: String,
    pub description: Option<String>,
}

impl AuthorizedNode {
    pub fn from_keypair(kp: &NodeKeypair, label: impl Into<String>) -> Self {
        Self {
            node_id: kp.node_id(),
            label: label.into(),
            description: None,
        }
    }
}

pub fn verify_signature(
    public_key: &[u8; 32],
    message: &[u8],
    signature_bytes: &[u8; 64],
) -> Result<(), IdentityError> {
    let public = PublicKey::from_bytes(public_key).map_err(|_| IdentityError::InvalidPublicKey)?;
    let signature =
        Signature::from_bytes(signature_bytes).map_err(|_| IdentityError::InvalidSignature)?;
    public
        .verify(message, &signature)
        .map_err(|_| IdentityError::VerificationFailed)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthorizationRegistry {
    nodes: Vec<AuthorizedNode>,
}

impl AuthorizationRegistry {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    pub fn authorize(&mut self, node: AuthorizedNode) {
        if !self.nodes.iter().any(|n| n.node_id == node.node_id) {
            self.nodes.push(node);
        }
    }

    pub fn is_authorized(&self, node_id: &NodeId) -> bool {
        self.nodes.iter().any(|n| &n.node_id == node_id)
    }

    pub fn list(&self) -> &[AuthorizedNode] {
        &self.nodes
    }

    pub fn remove(&mut self, node_id: &NodeId) {
        self.nodes.retain(|n| &n.node_id != node_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypair_roundtrip_sign_verify() {
        let kp = NodeKeypair::generate();
        let msg = b"dragontrace-sync-v1";
        let sig = kp.sign(msg);
        let pk = kp.public_key_bytes();
        assert!(verify_signature(&pk, msg, &sig.to_bytes()).is_ok());
    }

    #[test]
    fn wrong_key_fails() {
        let kp1 = NodeKeypair::generate();
        let kp2 = NodeKeypair::generate();
        let msg = b"test";
        let sig = kp1.sign(msg);
        let pk2 = kp2.public_key_bytes();
        assert!(verify_signature(&pk2, msg, &sig.to_bytes()).is_err());
    }

    #[test]
    fn identity_separation() {
        let kp = NodeKeypair::generate();
        let id = kp.node_id();
        assert_eq!(id.public_key.len(), 32);
        let seed = [7u8; 32];
        let kp_a = NodeKeypair::from_bytes(seed);
        let kp_b = NodeKeypair::from_bytes(seed);
        assert_eq!(kp_a.node_id(), kp_b.node_id());
    }

    #[test]
    fn authorization_registry() {
        let kp = NodeKeypair::generate();
        let mut reg = AuthorizationRegistry::new();
        assert!(!reg.is_authorized(&kp.node_id()));
        reg.authorize(AuthorizedNode::from_keypair(&kp, "node-a"));
        assert!(reg.is_authorized(&kp.node_id()));
        reg.remove(&kp.node_id());
        assert!(!reg.is_authorized(&kp.node_id()));
    }
}
