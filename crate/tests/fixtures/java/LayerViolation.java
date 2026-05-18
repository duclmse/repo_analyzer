package com.example.controller;

import com.example.repository.UserRepository;

public class UserController {
    private final UserRepository repo;

    public UserController(UserRepository repo) {
        this.repo = repo;
    }

    public void listUsers() {
        repo.findAll();
    }
}
