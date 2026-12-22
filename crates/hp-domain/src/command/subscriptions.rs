//! Commands of subscriptions (03 §9.7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::id::SubscriptionId;
use crate::profile::RouteName;
use crate::route::Password;
use crate::subscription::SubscriptionCard;

/// Lists the subscriptions that bring servers, without their addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionList {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionListOutput {
    pub items: Vec<SubscriptionCard>,
    /// The ones that are being read now.
    pub refreshing: Vec<SubscriptionId>,
}

/// Adds a subscription: reads its address and saves the servers it gives. Nothing is saved when it
/// cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionAdd {
    /// It lets anybody in, so no answer has it.
    pub url: Password,
    /// Without it the name comes from the provider.
    #[serde(default)]
    pub name: Option<RouteName>,
}

/// Reads subscriptions again. Answers at once; `subscription_list` tells the results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionRefresh {
    pub subscription_ids: Vec<SubscriptionId>,
}

/// Removes a subscription with the servers nobody uses. The others stay as if they had been
/// added by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionDelete {
    pub subscription_id: SubscriptionId,
}

macro_rules! request {
    ($ty:ty, $name:literal, $meta:expr, $output:ty) => {
        impl Request for $ty {
            const NAME: &'static str = $name;
            const META: CommandMeta = $meta;
            type Output = $output;
        }
    };
}

request!(
    SubscriptionList,
    "subscription_list",
    CommandMeta::immediate(true),
    SubscriptionListOutput
);
request!(
    SubscriptionAdd,
    "subscription_add",
    CommandMeta::immediate(false).slow(),
    SubscriptionCard
);
request!(
    SubscriptionRefresh,
    "subscription_refresh",
    CommandMeta::immediate(false),
    Ack
);
request!(
    SubscriptionDelete,
    "subscription_delete",
    CommandMeta {
        dangerous: true,
        ..CommandMeta::immediate(false)
    },
    Ack
);
