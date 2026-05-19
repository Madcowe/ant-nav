# Specification for ant-fold libray.

The aim is to create a library crate that can convert between autonomi xor addresses (256 bit numbers) and a determenitic co-ordinate in a specfied number of dimensions.

The ant-client library has been added to the work space for refresnce and imports but should not be directly altered.

Can we structue the project as ant-net (this folder) as a workspace and ant-fold as a crate within this workspace.

## Method for conversion

The most important requirments for the method in order of importance
- Giving a determanistic reslut so an xor address will always produce the same co-ordinates at a particular number of dimensions
- Simplicity and speed of computation as will likely be doing a vast amount of these.
- Giving a equalish distrobuted shape, so 2D will be squarish and 3d cubish etc

From my reading Z ordering seems like a good fit for this, are they any other options we should consider?

## API requirments

Functions that take an xor address and number of dimensions and return the coordinates for that number of dimensions.
Functins that take a set of co-ordinates and returns the xor address.

These should be easily compatiable with the ant-client api as they will be used together.
