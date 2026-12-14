// Copyright (c) 2019-present Dmitry Stepanov and Fyrox Engine contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! Dynamic type (dyntype for short) is a user-defined data structure that supports additional
//! features which makes it available from the editor and serializable to the standard asset format.

#![warn(missing_docs)]

use crate::reflect::TypeInfo;
use crate::{MutexSafeLock, err, reflect::prelude::*, visitor::prelude::*};
use fxhash::FxHashMap;
use parking_lot::{Mutex, MutexGuard};
use std::{
    any::{Any, TypeId, type_name},
    fmt::{Debug, Display, Formatter},
    ops::{Deref, DerefMut},
};
use uuid::Uuid;

/// A set of errors that may occur while working with dyntypes.
pub enum DynTypeError {
    /// The inner container was empty. This error indicates that either the dyntype was in default
    /// state, or its value was taken.
    Empty,
    /// Unable to deserialize a dynamic type, because there's no DynTypeConstructorContainer provided!
    NoConstructorContainerProvided,
    /// Unable to deserialize a dynamic type, because there's no constructor provided for the type!
    NoConstructorForTypeUuid(Uuid),
    /// Unable to perform downcasting.
    TypeCast {
        /// The actual name of the type.
        actual_type_name: &'static str,
        /// The name of the requested type.
        requested_type_name: &'static str,
    },
}

impl DynTypeError {
    fn into_boxed(self) -> Box<dyn std::error::Error + Send + Sync> {
        Box::new(self)
    }
}

impl Display for DynTypeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            DynTypeError::NoConstructorContainerProvided => {
                write!(
                    f,
                    "Unable to deserialize a dynamic type, because \
                    there's no DynTypeConstructorContainer provided!"
                )
            }
            DynTypeError::NoConstructorForTypeUuid(uuid) => {
                write!(
                    f,
                    "Unable to deserialize a dynamic type, because \
                    there's no constructor provided for the {uuid} type!"
                )
            }
            DynTypeError::Empty => {
                write!(f, "The container is empty")
            }
            DynTypeError::TypeCast {
                actual_type_name,
                requested_type_name,
            } => {
                write!(
                    f,
                    "The actual type ({actual_type_name}) of the \
                dynamic type is different ({requested_type_name})."
                )
            }
        }
    }
}

impl Debug for DynTypeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

impl std::error::Error for DynTypeError {}

/// Dynamic type (dyntype for short) is a user-defined data structure that supports additional
/// features which makes it available from the editor and serializable to the standard asset format.
pub trait DynType: Reflect + Visit + Debug + Send {
    /// Returns the type uuid of the value.
    fn type_uuid(&self) -> Uuid;
    /// Creates a boxed copy of the value.
    fn clone_box(&self) -> Box<dyn DynType>;
}

impl<T> DynType for T
where
    T: Clone + Visit + Reflect + Send,
{
    fn type_uuid(&self) -> Uuid {
        T::type_info().type_uuid
    }

    fn clone_box(&self) -> Box<dyn DynType> {
        Box::new(self.clone())
    }
}

impl dyn DynType {
    /// Tries to downcast the boxed version of the dyntype to the specified type.
    pub fn downcast<T: DynType>(self: Box<dyn DynType>) -> Result<Box<T>, Box<dyn DynType>> {
        if self.is::<T>() {
            Ok((self as Box<dyn Any>).downcast().unwrap())
        } else {
            Err(self)
        }
    }

    /// Tries to downcast the boxed version of the dyntype to the specified type, unbox it and
    /// return to the caller.
    pub fn take<T: DynType>(self: Box<dyn DynType>) -> Result<T, Box<dyn DynType>> {
        self.downcast::<T>().map(|value| *value)
    }

    /// Checks whether the inner type is the same as the specified one.
    #[inline]
    pub fn is<T: DynType>(&self) -> bool {
        self.type_id() == TypeId::of::<T>()
    }
}

/// A container for a boxed dyntype.
#[derive(Debug, Reflect)]
#[reflect(type_uuid = "87d9ef74-09a9-4228-a2d1-df270b50fddb")]
pub struct DynTypeWrapper(#[reflect(deref, display_name = "Data")] pub Box<dyn DynType>);

impl Clone for DynTypeWrapper {
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl PartialEq for DynTypeWrapper {
    fn eq(&self, other: &Self) -> bool {
        self.0.try_compare(other.0.deref()).unwrap_or_default()
    }
}

/// "Nullable" container for a dyntype. This container is essentially a wrapper for [`Option`] that
/// supports additional functionality and handles serialization for you.
#[derive(Default, Reflect, Clone, PartialEq, Debug)]
#[reflect(type_uuid = "c0510bdd-36cd-451c-975b-9333b18db308")]
pub struct DynTypeContainer(pub Option<DynTypeWrapper>);

impl DynTypeContainer {
    /// Creates a new non-empty container.
    pub fn new<T: DynType>(value: T) -> Self {
        Self(Some(DynTypeWrapper(Box::new(value))))
    }

    /// Tries to take and downcast the actual value in the container to the specified type and return it
    /// to the caller.
    pub fn try_take<T: DynType>(&mut self) -> Result<T, DynTypeError> {
        match self.0.take() {
            None => Err(DynTypeError::Empty),
            Some(wrapper) => match wrapper.0.take::<T>() {
                Ok(casted) => Ok(casted),
                Err(value) => {
                    let actual_type_name = (*value).type_info_ref().type_name;
                    self.0.replace(DynTypeWrapper(value));
                    Err(DynTypeError::TypeCast {
                        actual_type_name,
                        requested_type_name: type_name::<T>(),
                    })
                }
            },
        }
    }

    /// Same as [`Self::try_take`], but fallbacks to the default value of the given type and prints
    /// error reason to the log.
    pub fn try_take_or_default<T: DynType + Default>(&mut self) -> T {
        self.try_take::<T>().unwrap_or_else(|err| {
            err!("Unable to take dyntype data! Reason: {err}",);
            T::default()
        })
    }

    /// Tries to return a reference to the inner value. Returns [`None`] if the container is empty.
    pub fn value_ref(&self) -> Option<&dyn DynType> {
        self.0.as_ref().map(|v| &*v.0)
    }

    /// Tries to return a reference to the inner value. Returns [`None`] if the container is empty.
    pub fn value_mut(&mut self) -> Option<&mut dyn DynType> {
        self.0.as_mut().map(|v| &mut *v.0)
    }

    /// Tries downcast the actual value in the container to the specified type and return it
    /// to the caller.
    pub fn data_ref<T: DynType>(&self) -> Result<&T, DynTypeError> {
        let value = self.value_ref().ok_or(DynTypeError::Empty)?;
        (value as &dyn Any)
            .downcast_ref()
            .ok_or_else(|| DynTypeError::TypeCast {
                actual_type_name: value.type_info_ref().type_name,
                requested_type_name: type_name::<T>(),
            })
    }

    /// Tries downcast the actual value in the container to the specified type and return it
    /// to the caller.
    pub fn data_mut<T: DynType>(&mut self) -> Result<&mut T, DynTypeError> {
        let value = self.value_mut().ok_or(DynTypeError::Empty)?;
        let actual_type_name = value.type_info_ref().type_name;
        (value as &mut dyn Any)
            .downcast_mut()
            .ok_or_else(|| DynTypeError::TypeCast {
                actual_type_name,
                requested_type_name: type_name::<T>(),
            })
    }
}

impl Visit for DynTypeContainer {
    fn visit(&mut self, name: &str, visitor: &mut Visitor) -> VisitResult {
        let mut region = visitor.enter_region(name)?;

        let mut uuid = self
            .0
            .as_ref()
            .map(|ty| ty.0.type_uuid())
            .unwrap_or_default();
        uuid.visit("TypeUuid", &mut region)?;

        if region.is_reading() {
            if uuid.is_nil() {
                // Keep the container empty.
            } else {
                let constructors = region
                    .blackboard
                    .get::<DynTypeConstructorContainer>()
                    .ok_or_else(|| DynTypeError::NoConstructorContainerProvided.into_boxed())?;

                let mut data = constructors
                    .try_create(&uuid)
                    .ok_or_else(|| DynTypeError::NoConstructorForTypeUuid(uuid).into_boxed())?;

                data.visit("DynTypeData", &mut region)?;

                self.0 = Some(DynTypeWrapper(data));
            }
        } else if let Some(ty) = self.0.as_mut() {
            ty.0.visit("DynTypeData", &mut region)?;
        }

        Ok(())
    }
}

/// A type alias for a boxed closure that can be used to create an instance of a type that
/// implements [`DynType`] trait.
pub type DynTypeConstructor = Box<dyn Fn() -> Box<dyn DynType> + Send + 'static>;

/// A set of parameters that describes a dyntype constructor. It's main purpose is to attach additional
/// information (such as name) to make it human-friendly.
pub struct DynTypeConstructorDefinition {
    /// A human-readable name of the type that will be constructed by the constructor.
    pub name: String,
    /// A boxed closure that creates instances of a dyntype.
    pub constructor: DynTypeConstructor,
    /// A name of the assembly this constructor is from.
    pub assembly_name: &'static str,
}

impl PartialEq for DynTypeConstructorDefinition {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && std::ptr::addr_eq(self.constructor.deref(), other.constructor.deref())
            && self.assembly_name == other.assembly_name
    }
}

/// A set of constructors that allows to create a dyntype by its type uuid.
#[derive(Default, Reflect)]
#[reflect(
    hide_all,
    non_cloneable,
    type_uuid = "2a5937b8-b139-4dce-8765-4d63ea17c0e0"
)] // TODO
pub struct DynTypeConstructorContainer {
    map: Mutex<FxHashMap<Uuid, DynTypeConstructorDefinition>>,
}

impl PartialEq for DynTypeConstructorContainer {
    fn eq(&self, other: &Self) -> bool {
        *self.map.lock() == *other.map.lock()
    }
}

impl Debug for DynTypeConstructorContainer {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "DynTypeConstructorContainer")
    }
}

impl DynTypeConstructorContainer {
    /// Tries to create a dyntype by its type uuid. Returns [`None`] if there's no constructor
    /// for the given uuid.
    pub fn try_create(&self, type_uuid: &Uuid) -> Option<Box<dyn DynType>> {
        self.map
            .safe_lock()
            .get(type_uuid)
            .map(|c| (*c.constructor)())
    }

    /// Registers a new type `T` that belongs to an entity `A` (usually a plugin) with the
    /// human-readable `name`.
    pub fn add<T, A>(&self, name: &str) -> &Self
    where
        T: Default + DynType,
        A: Reflect,
    {
        let old = self.map.safe_lock().insert(
            T::type_info().type_uuid,
            DynTypeConstructorDefinition {
                name: name.to_string(),
                constructor: Box::new(|| Box::new(T::default())),
                assembly_name: A::type_info().assembly_name,
            },
        );

        assert!(old.is_none());

        self
    }

    /// Adds a new constructor.
    pub fn add_custom(
        &self,
        type_uuid: Uuid,
        constructor: DynTypeConstructorDefinition,
    ) -> Result<(), String> {
        let mut map = self.map.safe_lock();
        let old = map.insert(type_uuid, constructor);

        assert!(old.is_none());

        Ok(())
    }

    /// Removes a constructor at the given uuid.
    pub fn remove(&self, type_uuid: &Uuid) -> Option<DynTypeConstructorDefinition> {
        self.map.safe_lock().remove(type_uuid)
    }

    /// Returns an immutable reference to the inner container of constructors.
    pub fn inner(&self) -> MutexGuard<FxHashMap<Uuid, DynTypeConstructorDefinition>> {
        self.map.safe_lock()
    }

    /// Removes all constructors at once.
    pub fn clear(&self) {
        self.inner().clear();
    }
}
